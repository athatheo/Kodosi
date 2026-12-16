use std::cell::{OnceCell, RefCell};

use dispatch2::DispatchQueue;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, NSObjectProtocol},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy,
    NSApplicationDidChangeScreenParametersNotification, NSImage, NSMenu, NSMenuItem, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength, NSWindow, NSWorkspace,
    NSWorkspaceScreensDidSleepNotification, NSWorkspaceScreensDidWakeNotification,
    NSWorkspaceSessionDidBecomeActiveNotification, NSWorkspaceSessionDidResignActiveNotification,
};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGDisplayBounds, CGMainDisplayID};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotificationCenter, NSString, ns_string,
};
use screen::{Notice, link::Source};
use tokio::sync::mpsc;

use super::{
    hand::Tap,
    layout,
    pointer::Pointing,
    session::{self, Event},
};

thread_local! {
    static SHELL: OnceCell<Shell> = const { OnceCell::new() };
}

struct Shell {
    main: MainThreadMarker,
    stop: Retained<StopButton>,
    _changes: Retained<Changes>,
    notice: RefCell<Option<Retained<NSStatusItem>>>,
    pointer: RefCell<Pointing>,
    hand: RefCell<Option<Tap>>,
}

pub(super) fn run(main: MainThreadMarker, token: String) {
    let app = NSApplication::sharedApplication(main);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let (say, saying) = mpsc::channel(session::MESSAGES);
    let (events, hearing) = mpsc::unbounded_channel();
    let shell = Shell {
        main,
        stop: StopButton::new(main, events.clone()),
        _changes: Changes::observe(main, events.clone()),
        notice: RefCell::new(None),
        pointer: RefCell::new(Pointing::new(say.clone())),
        hand: RefCell::new(None),
    };
    layout::learn();
    SHELL.with(|cell| {
        cell.get_or_init(|| shell);
    });
    let linked = std::thread::Builder::new()
        .name("kodosi-screen-link".to_owned())
        .spawn(move || {
            session::serve(token, say, saying, events, hearing);
            DispatchQueue::main().exec_async(|| with(Shell::quit));
        });
    if linked.is_ok() {
        app.run();
    }
}

pub(super) fn notice(notice: Option<Notice>) {
    DispatchQueue::main().exec_async(move || with(|shell| shell.notice(notice.as_ref())));
}

pub(super) fn follow(capture: Option<(Source, u64)>, input: bool) {
    DispatchQueue::main().exec_async(move || {
        with(|shell| {
            shell.pointer.borrow_mut().follow(capture);
            // Without Accessibility, macOS asks for Input Monitoring when a tap hears keys.
            let mut hand = shell.hand.borrow_mut();
            if !input {
                *hand = None;
            } else if hand.as_ref().is_none_or(|tap| !tap.matches_target()) {
                *hand = Tap::new();
            }
        });
    });
}

async fn ask<T: Send + 'static>(look: impl FnOnce(&Shell) -> T + Send + 'static) -> Option<T> {
    let (reply, answer) = tokio::sync::oneshot::channel();
    DispatchQueue::main().exec_async(move || with(|shell| drop(reply.send(look(shell)))));
    tokio::time::timeout(std::time::Duration::from_secs(1), answer)
        .await
        .ok()?
        .ok()
}

pub(super) async fn listening() -> bool {
    ask(|shell| shell.hand.borrow().as_ref().is_some_and(Tap::enabled)).await == Some(true)
}

/// The window that a click at this point reaches. The list of windows cannot say it: the
/// Dock keeps a window over the whole screen that lets clicks through, and so do overlays.
pub(super) async fn window_under(at: CGPoint) -> Option<u32> {
    let window = ask(move |shell| {
        // AppKit measures up from the bottom of the main display.
        let height = CGDisplayBounds(CGMainDisplayID()).size.height;
        NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(
            CGPoint::new(at.x, height - at.y),
            0,
            shell.main,
        )
    });
    u32::try_from(window.await?).ok()
}

pub(super) fn resume_after_timeout() {
    with(|shell| {
        if let Some(tap) = shell.hand.borrow().as_ref() {
            tap.resume();
        }
    });
}

pub(super) fn physical(action: session::Physical) {
    with(|shell| drop(shell.stop.ivars().send(Event::Physical(action))));
}

pub(super) fn pointing(look: impl FnOnce(&mut Pointing)) {
    with(|shell| look(&mut shell.pointer.borrow_mut()));
}

fn with(work: impl FnOnce(&Shell)) {
    SHELL.with(|cell| {
        if let Some(shell) = cell.get() {
            work(shell);
        }
    });
}

impl Shell {
    fn notice(&self, notice: Option<&Notice>) {
        let bar = NSStatusBar::systemStatusBar();
        let mut shown = self.notice.borrow_mut();
        let Some(notice) = notice else {
            if let Some(item) = shown.take() {
                bar.removeStatusItem(&item);
            }
            return;
        };
        let item =
            shown.get_or_insert_with(|| bar.statusItemWithLength(NSVariableStatusItemLength));
        let watching = NSString::from_str(&notice.watching);
        if let Some(button) = item.button(self.main) {
            let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                ns_string!("eye"),
                Some(&watching),
            );
            if let Some(image) = image {
                image.setTemplate(true);
                button.setImage(Some(&image));
            }
            button.setToolTip(Some(&watching));
        }
        let menu = NSMenu::new(self.main);
        menu.setAutoenablesItems(false);
        let who = NSMenuItem::new(self.main);
        who.setTitle(&watching);
        who.setEnabled(false);
        menu.addItem(&who);
        menu.addItem(&NSMenuItem::separatorItem(self.main));
        // SAFETY: `self.stop` implements `stop:` and lives as long as the app.
        let stop = unsafe {
            let stop = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(self.main),
                &NSString::from_str(&notice.stop),
                Some(sel!(stop:)),
                ns_string!(""),
            );
            stop.setTarget(Some(&self.stop));
            stop
        };
        menu.addItem(&stop);
        item.setMenu(Some(&menu));
    }

    fn quit(&self) {
        NSApplication::sharedApplication(self.main).terminate(None);
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KodosiScreenStop"]
    #[ivars = mpsc::UnboundedSender<Event>]
    struct StopButton;

    unsafe impl NSObjectProtocol for StopButton {}

    impl StopButton {
        #[unsafe(method(stop:))]
        fn stop(&self, _sender: Option<&AnyObject>) {
            drop(self.ivars().send(Event::Stopped));
            with(|shell| shell.notice(None));
        }
    }
);

impl StopButton {
    fn new(main: MainThreadMarker, events: mpsc::UnboundedSender<Event>) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(events);
        // SAFETY: `this` is freshly allocated, and `NSObject`'s `init` takes no arguments.
        unsafe { msg_send![super(this), init] }
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KodosiScreenChanges"]
    #[ivars = mpsc::UnboundedSender<Event>]
    struct Changes;

    unsafe impl NSObjectProtocol for Changes {}

    impl Changes {
        #[unsafe(method(changed:))]
        fn changed(&self, _notification: Option<&AnyObject>) {
            drop(self.ivars().send(Event::Changed));
        }

        #[unsafe(method(layoutChanged:))]
        fn layout_changed(&self, _notification: Option<&AnyObject>) {
            layout::learn();
        }
    }
);

impl Changes {
    fn observe(main: MainThreadMarker, events: mpsc::UnboundedSender<Event>) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(events);
        // SAFETY: `this` is freshly allocated, and `NSObject`'s `init` takes no arguments.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: changed: takes the notification and this observer lives with the app.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &this,
                sel!(changed:),
                Some(NSApplicationDidChangeScreenParametersNotification),
                None,
            );
        }
        let distributed = NSDistributedNotificationCenter::defaultCenter();
        for name in [
            ns_string!("com.apple.screenIsLocked"),
            ns_string!("com.apple.screenIsUnlocked"),
        ] {
            // SAFETY: `changed:` takes the notification, and `this` lives as long as the app.
            unsafe {
                distributed.addObserver_selector_name_object(
                    &this,
                    sel!(changed:),
                    Some(name),
                    None,
                );
            }
        }
        // SAFETY: `layoutChanged:` takes the notification, and `this` lives as long as the app.
        unsafe {
            distributed.addObserver_selector_name_object(
                &this,
                sel!(layoutChanged:),
                Some(ns_string!(
                    "com.apple.Carbon.TISNotifySelectedKeyboardInputSourceChanged"
                )),
                None,
            );
        }
        let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
        // SAFETY: AppKit's notification name constants live for the whole program.
        let names = unsafe {
            [
                NSWorkspaceScreensDidSleepNotification,
                NSWorkspaceScreensDidWakeNotification,
                NSWorkspaceSessionDidBecomeActiveNotification,
                NSWorkspaceSessionDidResignActiveNotification,
            ]
        };
        for name in names {
            // SAFETY: `changed:` takes the notification, and `this` lives as long as the app.
            unsafe {
                workspace.addObserver_selector_name_object(&this, sel!(changed:), Some(name), None);
            }
        }
        this
    }
}
