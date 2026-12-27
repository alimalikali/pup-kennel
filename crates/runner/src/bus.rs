//! Talks to systemd's user manager over D-Bus.

use std::{
    collections::VecDeque,
    fmt::{self, Display, Formatter},
    future::poll_fn,
    os::unix::net::UnixStream,
    path::Path,
    pin::Pin,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Duration,
};

use futures_core::Stream;
use serde::Serialize;
use zbus::{
    Connection, DBusError, DynamicType, MatchRule, Message, MessageStream, ObjectPath, OwnedObjectPath,
    OwnedVariant, Variant, block_on, connection::Builder, fdo, message,
};

use crate::names;

const SYSTEMD: &str = "org.freedesktop.systemd1";
const MANAGER_PATH: &str = "/org/freedesktop/systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";

/// How long systemd may take to answer. It needs a few milliseconds, unless something is broken.
pub const LIMIT: Duration = Duration::from_secs(10);

/// How often to look whether an answer can still come.
const LOOK: Duration = Duration::from_millis(5);

/// Settings of a unit, by their names in systemd.
pub type Properties<'p> = Vec<(&'static str, Variant<'p>)>;

/// Why something was not done.
#[derive(Debug)]
pub enum Refusal {
    /// systemd does not know the unit, or it does not run.
    NoUnit,
    /// An older unit with the same name is still there.
    Exists,
    /// systemd still works on the unit. Asking again helps.
    Busy,
    /// systemd tried, and this is the result in its own word, such as `failed`.
    Result(String),
    /// Anything else, in systemd's own words.
    Other(String),
    /// It took too long.
    TimedOut(Duration),
    /// Nobody answers.
    Unreachable(zbus::Error),
}

impl Display for Refusal {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoUnit => f.write_str("it does not run"),
            Self::Exists => f.write_str("its last run has not ended yet"),
            Self::Busy => f.write_str("it is busy with something else"),
            Self::Result(result) => write!(f, "the result was \"{result}\""),
            Self::Other(text) => f.write_str(text),
            Self::TimedOut(limit) => write!(f, "there was no answer within {} seconds", limit.as_secs()),
            Self::Unreachable(error) => write!(f, "{error}"),
        }
    }
}

impl From<zbus::Error> for Refusal {
    fn from(error: zbus::Error) -> Self {
        match error {
            zbus::Error::MethodError(name, text, _) => {
                match name.as_str().strip_prefix("org.freedesktop.systemd1.") {
                    Some("NoSuchUnit" | "UnitInactive") => Self::NoUnit,
                    Some("UnitExists") => Self::Exists,
                    Some("UnitBusy" | "FreezeCancelled") => Self::Busy,
                    _ => Self::Other(text.unwrap_or_else(|| name.to_string())),
                }
            }
            zbus::Error::FDO(error) => match *error {
                fdo::Error::ServiceUnknown(_) | fdo::Error::NameHasNoOwner(_) | fdo::Error::NoReply(_) => {
                    Self::Unreachable(zbus::Error::FDO(error))
                }
                // How older versions say that they are busy.
                fdo::Error::Failed(text) if text.contains("still in progress") => Self::Busy,
                other => Self::Other(other.description().unwrap_or(other.name().as_str()).to_owned()),
            },
            zbus::Error::InputOutput(error) if error.kind() == std::io::ErrorKind::TimedOut => {
                Self::TimedOut(LIMIT)
            }
            other => Self::Unreachable(other),
        }
    }
}

/// A connection to systemd.
#[derive(Debug)]
pub struct Bus {
    connection: Connection,
    jobs: Arc<Jobs>,
}

impl Bus {
    /// Connect. `session` is the runtime folder of the user's session.
    ///
    /// A thread of its own keeps the connection going and writes down the results of jobs. That is also
    /// how a bus that takes the call and then says nothing can't hold up more than [`LIMIT`].
    pub fn connect(session: &Path) -> Result<Self, zbus::Error> {
        let jobs = Arc::new(Jobs::default());
        let (session, listener) = (session.to_owned(), Arc::clone(&jobs));
        let (sender, receiver) = mpsc::channel();
        thread::Builder::new().name("systemd".into()).spawn(move || {
            block_on(async {
                let (connection, news) = open(&session).await.map_or_else(
                    |error| (Err(error), None),
                    |(connection, news)| (Ok(connection), Some(news)),
                );
                let is_wanted = sender.send(connection).is_ok();
                if let Some(news) = news.filter(|_| is_wanted) {
                    listener.listen(news).await;
                }
            });
        })?;
        let silence = |_| zbus::Error::Failure("the session bus does not answer".into());
        Ok(Self { connection: receiver.recv_timeout(LIMIT).map_err(silence)??, jobs })
    }

    /// Whether the connection is lost.
    pub fn is_closed(&self) -> bool {
        self.connection.is_closed()
    }

    /// Start a unit that exists only until it ends, and wait until its command runs.
    pub fn start(&self, unit: &str, properties: &Properties<'_>) -> Result<(), Refusal> {
        let others: Vec<(&str, Properties<'_>)> = Vec::new();
        self.job("StartTransientUnit", &(unit, "fail", properties, others), LIMIT)
    }

    /// Stop a unit and wait until it has ended.
    pub fn stop(&self, unit: &str, limit: Duration) -> Result<(), Refusal> {
        self.job("StopUnit", &(unit, "replace"), limit)
    }

    /// Force every process of a unit to end.
    pub fn kill(&self, unit: &str) -> Result<(), Refusal> {
        self.manager("KillUnit", &(unit, "all", 9)).map(drop)
    }

    /// Forget that a unit failed. systemd keeps it until then, and its name can't be used again.
    pub fn reset(&self, unit: &str) -> Result<(), Refusal> {
        self.manager("ResetFailedUnit", &unit).map(drop)
    }

    /// Stop the processes of a unit where they are. Returns when all of them have stopped, or when
    /// `is_there` says that the unit is gone.
    pub fn freeze(&self, unit: &str, is_there: impl Fn() -> bool) -> Result<(), Refusal> {
        self.ask_while("FreezeUnit", unit, is_there)
    }

    /// Let the processes of a frozen unit go on, as long as it is there.
    pub fn thaw(&self, unit: &str, is_there: impl Fn() -> bool) -> Result<(), Refusal> {
        self.ask_while("ThawUnit", unit, is_there)
    }

    /// Ask for something that systemd may never answer. It waits for the kernel to say that the
    /// processes stopped or went on, and forgets who asked when the unit ends before that.
    fn ask_while(
        &self,
        member: &'static str,
        unit: &str,
        is_there: impl Fn() -> bool,
    ) -> Result<(), Refusal> {
        let (connection, unit) = (self.connection.clone(), unit.to_owned());
        let (sender, receiver) = mpsc::channel();
        let ask = move || {
            let call = connection.call_method(Some(SYSTEMD), MANAGER_PATH, Some(MANAGER), member, &unit);
            // Nobody listens any more when the unit is gone.
            let _ = sender.send(block_on(call));
        };
        thread::Builder::new().name("systemd-answer".into()).spawn(ask).map_err(zbus::Error::from)?;
        loop {
            match receiver.recv_timeout(LOOK) {
                Ok(answer) => return Ok(answer.map(drop)?),
                Err(RecvTimeoutError::Timeout) if is_there() => {}
                Err(_) => return Err(Refusal::NoUnit),
            }
        }
    }

    /// The units that match and that ended badly.
    pub fn failed(&self, pattern: &str) -> Result<Vec<String>, Refusal> {
        type Unit =
            (String, String, String, String, String, String, OwnedObjectPath, u32, String, OwnedObjectPath);
        let answer = self.manager("ListUnitsByPatterns", &(vec!["failed"], vec![pattern]))?;
        let units: Vec<Unit> = answer.body().deserialize()?;
        Ok(units.into_iter().map(|unit| unit.0).collect())
    }

    /// A fact about a service.
    pub fn service<T>(&self, unit: &str, property: &str) -> Result<T, Refusal>
    where
        T: TryFrom<OwnedVariant, Error = zbus::Error>,
    {
        self.fact(unit, "org.freedesktop.systemd1.Service", property)
    }

    /// Whether systemd knows that a unit has ended, however it ended.
    pub fn has_ended(&self, unit: &str) -> Result<bool, Refusal> {
        let state: String = self.fact(unit, "org.freedesktop.systemd1.Unit", "ActiveState")?;
        Ok(matches!(state.as_str(), "inactive" | "failed"))
    }

    fn fact<T>(&self, unit: &str, interface: &str, property: &str) -> Result<T, Refusal>
    where
        T: TryFrom<OwnedVariant, Error = zbus::Error>,
    {
        let answer = self.manager("LoadUnit", &unit)?;
        let path: OwnedObjectPath = answer.body().deserialize()?;
        self.property(path.as_str(), interface, property)
    }

    /// systemd's version, such as `255.4-1ubuntu8`.
    pub fn version(&self) -> Result<String, Refusal> {
        self.property(MANAGER_PATH, MANAGER, "Version")
    }

    fn property<T>(&self, path: &str, interface: &str, property: &str) -> Result<T, Refusal>
    where
        T: TryFrom<OwnedVariant, Error = zbus::Error>,
    {
        let answer = self.ask(path, "org.freedesktop.DBus.Properties", "Get", &(interface, property))?;
        let value: OwnedVariant = answer.body().deserialize()?;
        Ok(value.try_into()?)
    }

    /// Ask for something that takes a while, and wait until it is done.
    fn job(
        &self,
        member: &str,
        arguments: &(impl Serialize + DynamicType),
        limit: Duration,
    ) -> Result<(), Refusal> {
        let answer = self.manager(member, arguments)?;
        let job: OwnedObjectPath = answer.body().deserialize()?;
        match self.jobs.wait(&job, limit)?.as_str() {
            "done" => Ok(()),
            result => Err(Refusal::Result(result.to_owned())),
        }
    }

    fn manager(&self, member: &str, arguments: &(impl Serialize + DynamicType)) -> Result<Message, Refusal> {
        self.ask(MANAGER_PATH, MANAGER, member, arguments)
    }

    fn ask(
        &self,
        path: &str,
        interface: &str,
        member: &str,
        arguments: &(impl Serialize + DynamicType),
    ) -> Result<Message, Refusal> {
        let answer = self.connection.call_method(Some(SYSTEMD), path, Some(interface), member, arguments);
        Ok(block_on(answer)?)
    }
}

impl Drop for Bus {
    /// The thread that listens holds the connection too. It ends when the connection is closed.
    fn drop(&mut self) {
        // One that can't even be closed is lost already.
        let _ = block_on(self.connection.clone().close());
    }
}

/// Connect, and ask systemd to tell when a job is finished.
async fn open(session: &Path) -> Result<(Connection, MessageStream), zbus::Error> {
    // The address in the environment comes second: a program that runs in a session of its own may have
    // another bus there, on which nobody knows systemd.
    let builder = match UnixStream::connect(session.join("bus")) {
        Ok(stream) => Builder::unix_stream(stream),
        Err(_) => Builder::session(),
    };
    let connection = builder.method_timeout(LIMIT).build().await?;
    let finished = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .sender(SYSTEMD)
        .interface(MANAGER)
        .member("JobRemoved")
        .build()?;
    let news = MessageStream::for_match_rule(finished, &connection, None).await?;
    connection.call_method(Some(SYSTEMD), MANAGER_PATH, Some(MANAGER), "Subscribe", &()).await?;
    Ok((connection, news))
}

/// The results of finished jobs. A job may be finished before the answer that names it is read, so they
/// are written down for whoever asks next.
#[derive(Debug, Default)]
struct Jobs {
    book: Mutex<Book>,
    news: Condvar,
}

#[derive(Debug, Default)]
struct Book {
    results: VecDeque<(OwnedObjectPath, String)>,
    closed: bool,
}

impl Jobs {
    /// Results of jobs that others started are never asked for, so only the last ones are kept.
    const KEPT: usize = 64;

    /// Write results down until the connection is lost.
    async fn listen(&self, mut news: MessageStream) {
        while let Some(message) = poll_fn(|context| Pin::new(&mut news).poll_next(context)).await {
            if let Ok(message) = message {
                self.write_down(&message);
            }
        }
        self.book.lock().unwrap_or_else(PoisonError::into_inner).closed = true;
        self.news.notify_all();
    }

    fn write_down(&self, message: &Message) {
        let body = message.body();
        let Ok((_, job, unit, result)) = body.deserialize::<(u32, ObjectPath<'_>, &str, &str)>() else {
            return;
        };
        if unit != names::WATCHER && names::project_of(unit).is_none() {
            return;
        }
        let mut book = self.book.lock().unwrap_or_else(PoisonError::into_inner);
        if book.results.len() == Self::KEPT {
            book.results.pop_front();
        }
        book.results.push_back((job.into(), result.to_owned()));
        self.news.notify_all();
    }

    fn wait(&self, job: &OwnedObjectPath, limit: Duration) -> Result<String, Refusal> {
        let place = |book: &Book| book.results.iter().position(|(path, _)| path == job);
        let book = self.book.lock().unwrap_or_else(PoisonError::into_inner);
        let waiting = |book: &mut Book| !book.closed && place(book).is_none();
        let (mut book, _) =
            self.news.wait_timeout_while(book, limit, waiting).unwrap_or_else(PoisonError::into_inner);
        match place(&book).and_then(|place| book.results.remove(place)) {
            Some((_, result)) => Ok(result),
            None if book.closed => {
                Err(Refusal::Unreachable(zbus::Error::Failure("the connection was lost".into())))
            }
            None => Err(Refusal::TimedOut(limit)),
        }
    }
}
