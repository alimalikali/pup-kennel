//! The desktop's own folder dialog, through the portal that every desktop offers for it.

use std::{
    collections::HashMap,
    ffi::OsString,
    future::poll_fn,
    os::unix::ffi::OsStringExt,
    path::PathBuf,
    pin::Pin,
    time::{Duration, Instant},
};

use futures_core::Stream;
use zbus::{
    Message, MessageStream, OwnedObjectPath, OwnedVariant, Variant, block_on, connection::Builder, message,
};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

/// The news to wait for: the dialog was closed, or the portal is gone and nobody will answer.
const NEWS: [&str; 2] = [
    "type='signal',sender='org.freedesktop.portal.Desktop',interface='org.freedesktop.portal.Request',\
     member='Response'",
    "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',\
     member='NameOwnerChanged',arg0='org.freedesktop.portal.Desktop'",
];

/// How long the portal may take to open the dialog. It may have to start first.
const PATIENCE: Duration = Duration::from_secs(30);

/// Nobody closes a dialog faster than this.
const AT_ONCE: Duration = Duration::from_secs(1);

/// This desktop has no folder dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("This desktop has no folder dialog. Type the path of the folder")]
pub struct NoDialog;

impl From<zbus::Error> for NoDialog {
    fn from(_: zbus::Error) -> Self {
        Self
    }
}

/// Let the person pick a folder. `None` when they close the dialog without one.
///
/// The dialog stays in front of the `window` with this name, which may be empty when nobody knows it.
/// Returns once they are done, and that may take minutes.
pub fn pick(window: &str) -> Result<Option<PathBuf>, NoDialog> {
    block_on(ask(window))
}

async fn ask(window: &str) -> Result<Option<PathBuf>, NoDialog> {
    let bus = Builder::session().method_timeout(PATIENCE).build().await?;
    // The answer may overtake the reply that says where it will come from. So listen first, and to the
    // answers of all requests.
    let mut news = MessageStream::from(&bus);
    for rule in NEWS {
        bus.call_method(Some(BUS), BUS_PATH, Some(BUS), "AddMatch", &rule).await?;
    }
    let options = HashMap::from([("directory", Variant::from(true))]);
    let question = (window, "Choose a project folder", options);
    let asked = Instant::now();
    let reply = bus.call_method(Some(PORTAL), PORTAL_PATH, Some(CHOOSER), "OpenFile", &question).await?;
    let request: OwnedObjectPath = reply.body().deserialize()?;
    loop {
        let message = poll_fn(|context| Pin::new(&mut news).poll_next(context)).await.ok_or(NoDialog)??;
        if is_portal_gone(&message) {
            return Err(NoDialog);
        }
        if let Some((code, results)) = answer_to(&request, &message) {
            return match code {
                0 => Ok(folder(results)),
                // "Ended in some other way". For some dialogs that means closed by the button in the
                // title bar, for others that they could not open.
                2 if asked.elapsed() < AT_ONCE => Err(NoDialog),
                _ => Ok(None),
            };
        }
    }
}

type Results = HashMap<String, OwnedVariant>;

fn answer_to(request: &OwnedObjectPath, message: &Message) -> Option<(u32, Results)> {
    let header = message.header();
    let is_answer = message.message_type() == message::Type::Signal
        && header.member().is_some_and(|member| member == "Response")
        && header.path().is_some_and(|path| path.as_str() == request.as_str());
    if is_answer { message.body().deserialize().ok() } else { None }
}

fn is_portal_gone(message: &Message) -> bool {
    message.header().member().is_some_and(|member| member == "NameOwnerChanged")
        && message.body().deserialize::<(&str, &str, &str)>().is_ok_and(|(_, _, owner)| owner.is_empty())
}

fn folder(mut results: Results) -> Option<PathBuf> {
    let addresses: Vec<String> = results.remove("uris")?.try_into().ok()?;
    local_path(addresses.first()?)
}

/// The path in an address such as `file:///home/ali/My%20app`. `None` for places on other computers.
fn local_path(address: &str) -> Option<PathBuf> {
    let place = address.strip_prefix("file://")?;
    let path = place.strip_prefix("localhost").unwrap_or(place);
    if !path.starts_with('/') {
        return None;
    }
    // Names are bytes and not always UTF-8, so each byte is decoded by itself.
    let mut name = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let Some((&first, others)) = rest.split_first() {
        let decoded = if first == b'%' { hexadecimal(others) } else { None };
        let (byte, tail) = decoded.unwrap_or((first, others));
        name.push(byte);
        rest = tail;
    }
    // Some dialogs end a folder with a slash. Going through the parts drops it.
    Some(PathBuf::from(OsString::from_vec(name)).components().collect())
}

/// The byte that two hexadecimal digits stand for, and what comes after them.
fn hexadecimal(text: &[u8]) -> Option<(u8, &[u8])> {
    let ([high, low], rest) = text.split_first_chunk()?;
    let digit = |digit: &u8| char::from(*digit).to_digit(16);
    let byte = digit(high)? * 16 + digit(low)?;
    Some((u8::try_from(byte).ok()?, rest))
}

#[cfg(test)]
mod tests {
    use std::{env, fs, path::Path, process::Command, sync::mpsc, thread};

    use tempfile::TempDir;
    use zbus::Connection;

    use super::*;

    #[test]
    fn addresses_become_paths_byte_by_byte() {
        let path = |address: &str| local_path(address).map(|path| path.into_os_string().into_vec());
        let is = |name: &str| Some(name.as_bytes().to_vec());
        assert_eq!(path("file:///home/ali/Dev"), is("/home/ali/Dev"));
        assert_eq!(path("file:///home/ali/My%20app"), is("/home/ali/My app"));
        assert_eq!(path("file:///home/ali/%D9%85%DB%8C%D8%B1%D8%A7"), is("/home/ali/میرا"));
        assert_eq!(path("file:///home/ali/میرا"), is("/home/ali/میرا"));
        assert_eq!(path("file:///home/ali/100%25%20done%2520"), is("/home/ali/100% done%20"));
        assert_eq!(path("file:///a%ffb"), Some(b"/a\xffb".to_vec()));
        assert_eq!(path("file:///a+b%2Bc"), is("/a+b+c"));
        assert_eq!(path("file:///odd%"), is("/odd%"));
        assert_eq!(path("file:///odd%2"), is("/odd%2"));
        assert_eq!(path("file:///odd%+1%zz"), is("/odd%+1%zz"));
        assert_eq!(path("file:///home/ali/Dev/"), is("/home/ali/Dev"));
        assert_eq!(path("file:///"), is("/"));
        assert_eq!(path("file://localhost/home"), is("/home"));
        assert_eq!(path("file://nas/home"), None);
        assert_eq!(path("sftp://nas/home"), None);
        assert_eq!(path(""), None);
    }

    /// Set while a test runs on a bus of its own.
    const MARK: &str = "KENNEL_TEST_PRIVATE_BUS";

    /// Without the folders that hold the services of this laptop, so its real portal never starts.
    const BUS_SETTINGS: &str = r#"<busconfig>
        <type>session</type>
        <listen>unix:tmpdir=/tmp</listen>
        <policy context="default">
            <allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/>
        </policy>
    </busconfig>"#;

    /// Run a test on a bus of its own: this program starts again there, only for the test `name`.
    fn on_a_private_bus(name: &str, test: impl FnOnce()) {
        if env::var_os(MARK).is_some() {
            return test();
        }
        let folder = TempDir::new().unwrap();
        let settings = folder.path().join("bus.conf");
        fs::write(&settings, BUS_SETTINGS).unwrap();
        let output = Command::new("timeout")
            .args(["60", "dbus-run-session", "--config-file"])
            .arg(settings)
            .arg("--")
            .arg(env::current_exe().unwrap())
            .args(["--exact", &format!("shell::folder_picker::tests::{name}"), "--nocapture"])
            .env(MARK, "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }

    /// Stands in for the portal. `answer` gets the first question, and the portal is gone when it returns.
    fn portal(answer: impl AsyncFnOnce(Connection, Message) + Send + 'static) {
        let (ready, is_ready) = mpsc::channel();
        let serve = async move || {
            let mut calls = Builder::session().name(PORTAL).build_message_stream().await.unwrap();
            ready.send(()).unwrap();
            loop {
                let call = poll_fn(|context| Pin::new(&mut calls).poll_next(context)).await.unwrap().unwrap();
                if call.message_type() == message::Type::MethodCall {
                    return answer(Connection::from(&calls), call).await;
                }
            }
        };
        thread::spawn(move || block_on(serve()));
        is_ready.recv().unwrap();
    }

    const REQUEST: &str = "/org/freedesktop/portal/desktop/request/1_7/any";

    const WINDOW: &str = "x11:2800003";

    async fn reply(bus: &Connection, call: &Message) {
        let request = OwnedObjectPath::try_from(REQUEST).unwrap();
        bus.reply(&call.header(), &request).await.unwrap();
    }

    async fn respond(bus: &Connection, path: &str, code: u32, addresses: &[&str]) {
        let results = HashMap::from([("uris", Variant::from(addresses.to_vec()))]);
        let nobody = None::<&str>;
        bus.emit_signal(nobody, path, "org.freedesktop.portal.Request", "Response", &(code, results))
            .await
            .unwrap();
    }

    #[test]
    fn a_picked_folder_comes_back() {
        on_a_private_bus("a_picked_folder_comes_back", || {
            portal(async |bus, call| {
                let body = call.body();
                let (window, title, options): (&str, &str, HashMap<&str, Variant<'_>>) =
                    body.deserialize().unwrap();
                assert_eq!(call.header().interface().unwrap(), CHOOSER);
                assert_eq!(call.header().member().unwrap(), "OpenFile");
                assert_eq!(window, WINDOW);
                assert_eq!(title, "Choose a project folder");
                assert_eq!(options["directory"], Variant::from(true));
                reply(&bus, &call).await;
                // The person looks around.
                thread::sleep(Duration::from_millis(300));
                respond(&bus, REQUEST, 0, &["file:///home/ali/My%20app"]).await;
            });
            assert_eq!(pick(WINDOW), Ok(Some(PathBuf::from("/home/ali/My app"))));
        });
    }

    #[test]
    fn an_answer_may_come_before_the_reply() {
        on_a_private_bus("an_answer_may_come_before_the_reply", || {
            portal(async |bus, call| {
                respond(&bus, REQUEST, 0, &["file:///quick"]).await;
                reply(&bus, &call).await;
            });
            assert_eq!(pick(WINDOW), Ok(Some(PathBuf::from("/quick"))));
        });
    }

    #[test]
    fn answers_to_others_do_not_count() {
        on_a_private_bus("answers_to_others_do_not_count", || {
            portal(async |bus, call| {
                reply(&bus, &call).await;
                respond(&bus, "/org/freedesktop/portal/desktop/request/1_8/x", 0, &["file:///other"]).await;
                respond(&bus, REQUEST, 0, &["file:///mine"]).await;
            });
            assert_eq!(pick(WINDOW), Ok(Some(PathBuf::from("/mine"))));
        });
    }

    #[test]
    fn a_closed_dialog_picks_nothing() {
        on_a_private_bus("a_closed_dialog_picks_nothing", || {
            portal(async |bus, call| {
                reply(&bus, &call).await;
                respond(&bus, REQUEST, 1, &[]).await;
            });
            assert_eq!(pick(WINDOW), Ok(None));
        });
    }

    #[test]
    fn closing_by_the_title_bar_picks_nothing() {
        on_a_private_bus("closing_by_the_title_bar_picks_nothing", || {
            portal(async |bus, call| {
                reply(&bus, &call).await;
                thread::sleep(AT_ONCE);
                respond(&bus, REQUEST, 2, &[]).await;
            });
            assert_eq!(pick(WINDOW), Ok(None));
        });
    }

    #[test]
    fn a_dialog_that_can_not_open_is_no_dialog() {
        on_a_private_bus("a_dialog_that_can_not_open_is_no_dialog", || {
            portal(async |bus, call| {
                reply(&bus, &call).await;
                respond(&bus, REQUEST, 2, &[]).await;
            });
            assert_eq!(pick(WINDOW), Err(NoDialog));
        });
    }

    #[test]
    fn a_desktop_without_a_portal_has_no_dialog() {
        on_a_private_bus("a_desktop_without_a_portal_has_no_dialog", || {
            assert_eq!(pick(WINDOW), Err(NoDialog));
        });
    }

    #[test]
    fn a_portal_without_a_file_chooser_has_no_dialog() {
        on_a_private_bus("a_portal_without_a_file_chooser_has_no_dialog", || {
            portal(async |bus, call| {
                let error = "org.freedesktop.DBus.Error.UnknownMethod";
                bus.reply_error(&call.header(), error, &"No such interface").await.unwrap();
                thread::sleep(Duration::from_secs(5));
            });
            assert_eq!(pick(WINDOW), Err(NoDialog));
        });
    }

    #[test]
    fn a_portal_that_crashes_does_not_leave_the_window_waiting() {
        on_a_private_bus("a_portal_that_crashes_does_not_leave_the_window_waiting", || {
            portal(async |bus, call| reply(&bus, &call).await);
            assert_eq!(pick(WINDOW), Err(NoDialog));
        });
    }

    #[test]
    fn a_session_without_a_bus_has_no_dialog() {
        let nowhere = Path::new("/nowhere");
        if env::var_os(MARK).is_some() {
            assert_eq!(pick(WINDOW), Err(NoDialog));
            return;
        }
        let status = Command::new(env::current_exe().unwrap())
            .args(["--exact", "shell::folder_picker::tests::a_session_without_a_bus_has_no_dialog"])
            .env(MARK, "1")
            .env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}", nowhere.join("bus").display()))
            .env("XDG_RUNTIME_DIR", nowhere)
            .status();
        assert!(status.unwrap().success());
    }
}
