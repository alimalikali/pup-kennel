//! The window: it draws what `present` says and passes on what people do.

mod desktop;
mod fonts;
mod form;
mod list;
mod notices;
mod panel;
#[cfg(test)]
mod pieces;
mod screen;
mod search;
mod state;
#[cfg(test)]
mod tests;

use std::{
    future::poll_fn,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
    task::{Poll, Waker},
    time::{Duration, Instant},
};

use slint::{CloseRequestResponse, ComponentHandle as _, PlatformError};

pub use screen::Screen;

use crate::messages::{Event, Request};

/// Hands an event to the window. It can be called from any thread, also before the window is open.
pub type Emit = Arc<dyn Fn(Event) + Send + Sync>;

/// How long the window waits for the first look, so that it opens with real content.
const FIRST_LOOK: Duration = Duration::from_millis(40);

/// What the window needs to know from the start.
#[derive(Clone, Debug)]
pub struct Options {
    /// The home folder, which is written as `~`.
    pub home: PathBuf,
}

/// Open the window and return when the app should end.
///
/// `start` gets the way to send events to the window, and returns the way to send requests to the worker.
pub fn run(start: impl FnOnce(Emit) -> Sender<Request>, options: Options) -> Result<(), PlatformError> {
    let (events, inbox) = mpsc::channel();
    let waker = Arc::new(Mutex::new(None::<Waker>));
    let emit: Emit = Arc::new({
        let waker = Arc::clone(&waker);
        move |event| {
            // Nobody listens any more once the window is closed for good.
            if events.send(event).is_ok()
                && let Some(waker) = waker.lock().unwrap_or_else(PoisonError::into_inner).take()
            {
                waker.wake();
            }
        }
    });

    // The worker takes its first look while the window is being made.
    let requests = start(emit);
    slint::BackendSelector::new().backend_name("winit".into()).renderer_name("software".into()).select()?;
    slint::set_xdg_app_id("pup-kennel")?;
    let screen = Screen::new(options.home)?;
    screen.send_to(requests);
    screen.app.window().on_close_requested({
        let screen = Rc::downgrade(&screen);
        move || {
            if let Some(screen) = screen.upgrade() {
                screen.closed();
            }
            CloseRequestResponse::HideWindow
        }
    });

    let deadline = Instant::now() + FIRST_LOOK;
    while !screen.has_looked()
        && let Ok(event) = inbox.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        screen.hear(event);
    }
    screen.draw();
    desktop::connect(&screen);
    desktop::open(&screen.app)?;
    slint::spawn_local(listen(Rc::clone(&screen), inbox, waker)).map_err(|error| error.to_string())?;
    let result = slint::run_event_loop_until_quit();
    // Slint keeps the window alive, so its end has to be told.
    screen.ask_no_more();
    result
}

/// Draw whatever arrives, for as long as the window lives.
async fn listen(screen: Rc<Screen>, inbox: Receiver<Event>, waker: Arc<Mutex<Option<Waker>>>) {
    poll_fn(|context| {
        // Before looking into the inbox, so that nothing that arrives in between is missed.
        *waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(context.waker().clone());
        let mut has_news = false;
        while let Ok(event) = inbox.try_recv() {
            screen.hear(event);
            has_news = true;
        }
        if has_news {
            screen.draw();
            // Minimising is not always announced.
            screen.look_around();
        }
        Poll::<()>::Pending
    })
    .await;
}
