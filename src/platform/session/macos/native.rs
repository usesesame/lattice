use super::{
    HostSession, SessionEvent, Watch, classify_iokit_power_message, classify_notification,
    decode_session_state, iokit_requires_power_ack,
};
use objc2::exception::catch;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{ClassType, DeclaredClass, declare_class, msg_send_id, mutability, sel};
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceScreensDidSleepNotification,
    NSWorkspaceScreensDidWakeNotification, NSWorkspaceSessionDidBecomeActiveNotification,
    NSWorkspaceSessionDidResignActiveNotification, NSWorkspaceWillPowerOffNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSNotificationSuspensionBehavior, ns_string,
};
use std::ffi::c_void;
use std::io;
use std::panic::AssertUnwindSafe;
use std::ptr::{NonNull, null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type CFTypeRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFStringRef = *const c_void;
type CFBooleanRef = *const c_void;
type CFRunLoopRef = *mut c_void;
type CFRunLoopMode = *const c_void;
type CFRunLoopSourceRef = *mut c_void;
type CFTypeID = usize;
type CFTimeInterval = f64;
type IOConnect = u32;
type IOObject = u32;
type IOService = u32;
type IONotificationPortRef = *mut c_void;
type IOServiceInterestCallback = unsafe extern "C" fn(
    refcon: *mut c_void,
    service: IOService,
    message_type: u32,
    message_argument: *mut c_void,
);

const CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const CF_RUN_LOOP_RUN_FINISHED: i32 = 1;
const POLL_INTERVAL: Duration = Duration::from_secs(1);

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: CFRunLoopMode;
    fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    fn CFRelease(cf: CFTypeRef);
    fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
    fn CFBooleanGetTypeID() -> CFTypeID;
    fn CFBooleanGetValue(boolean: CFBooleanRef) -> u8;
    fn CFDictionaryGetValue(the_dict: CFDictionaryRef, key: *const c_void) -> *const c_void;
    fn CFStringCreateWithBytes(
        alloc: *const c_void,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external_representation: u8,
    ) -> CFStringRef;
    fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFRunLoopMode);
    fn CFRunLoopRemoveSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFRunLoopMode);
    fn CFRunLoopRunInMode(
        mode: CFRunLoopMode,
        seconds: CFTimeInterval,
        return_after_source_handled: u8,
    ) -> i32;
    fn CFRunLoopStop(rl: CFRunLoopRef);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGSessionCopyCurrentDictionary() -> CFDictionaryRef;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IORegisterForSystemPower(
        refcon: *mut c_void,
        the_port_ref: *mut IONotificationPortRef,
        callback: IOServiceInterestCallback,
        notifier: *mut IOObject,
    ) -> IOConnect;
    fn IODeregisterForSystemPower(notifier: *mut IOObject) -> i32;
    fn IOAllowPowerChange(kernel_port: IOConnect, notification_id: isize) -> i32;
    fn IOServiceClose(connect: IOConnect) -> i32;
    fn IONotificationPortGetRunLoopSource(notify: IONotificationPortRef) -> CFRunLoopSourceRef;
    fn IONotificationPortDestroy(notify: IONotificationPortRef);
}

struct CfGuard(CFTypeRef);

impl Drop for CfGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CFRelease(self.0);
            }
        }
    }
}

struct RunLoopHandle(NonNull<c_void>);

unsafe impl Send for RunLoopHandle {}
unsafe impl Sync for RunLoopHandle {}

impl RunLoopHandle {
    fn current() -> io::Result<Self> {
        let raw = unsafe { CFRunLoopGetCurrent() };
        let Some(ptr) = NonNull::new(raw) else {
            return Err(io::Error::other("CFRunLoopGetCurrent returned null"));
        };
        unsafe {
            CFRetain(ptr.as_ptr());
        }
        Ok(Self(ptr))
    }

    fn stop(&self) {
        unsafe {
            CFRunLoopStop(self.0.as_ptr());
        }
    }
}

impl Drop for RunLoopHandle {
    fn drop(&mut self) {
        unsafe {
            CFRelease(self.0.as_ptr());
        }
    }
}

pub(super) struct Stop {
    stopped: AtomicBool,
    run_loop: Mutex<Option<RunLoopHandle>>,
}

impl Stop {
    pub(super) fn new() -> Self {
        Self {
            stopped: AtomicBool::new(false),
            run_loop: Mutex::new(None),
        }
    }

    fn attach(&self, handle: RunLoopHandle) -> bool {
        let mut guard = self
            .run_loop
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(handle);
        !self.stopped.load(Ordering::Acquire)
    }

    fn clear(&self) {
        let mut guard = self
            .run_loop
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = None;
    }

    pub(super) fn signal(&self) {
        self.stopped.store(true, Ordering::Release);
        self.wake();
    }

    fn wake(&self) {
        let guard = self
            .run_loop
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(handle) = guard.as_ref() {
            handle.stop();
        }
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

struct StopClearGuard<'a>(&'a Stop);

impl Drop for StopClearGuard<'_> {
    fn drop(&mut self) {
        self.0.clear();
    }
}

fn read_optional_bool(dict: CFDictionaryRef, key: &str) -> io::Result<Option<bool>> {
    let cf_key = unsafe {
        CFStringCreateWithBytes(
            null(),
            key.as_ptr(),
            key.len() as isize,
            CF_STRING_ENCODING_UTF8,
            0,
        )
    };
    if cf_key.is_null() {
        return Err(io::Error::other("CFStringCreateWithBytes failed"));
    }
    let _key_guard = CfGuard(cf_key);
    let value = unsafe { CFDictionaryGetValue(dict, cf_key) };
    if value.is_null() {
        return Ok(None);
    }
    if unsafe { CFGetTypeID(value) != CFBooleanGetTypeID() } {
        return Err(io::Error::other(format!(
            "unexpected macOS session value type for {key}"
        )));
    }
    Ok(Some(unsafe { CFBooleanGetValue(value) } != 0))
}

fn active() -> io::Result<bool> {
    let dict = unsafe { CGSessionCopyCurrentDictionary() };
    if dict.is_null() {
        return Err(io::Error::other("missing macOS GUI session state"));
    }
    let _dict_guard = CfGuard(dict);
    let on_console = read_optional_bool(dict, "kCGSessionOnConsoleKey")?;
    let screen_locked = read_optional_bool(dict, "CGSSessionScreenIsLocked")?;
    decode_session_state(on_console, screen_locked)
}

struct ObserverIvars {
    watch: Arc<Watch>,
    stop: Arc<Stop>,
}

declare_class!(
    struct SessionObserver;

    unsafe impl ClassType for SessionObserver {
        type Super = NSObject;
        type Mutability = mutability::InteriorMutable;
        const NAME: &'static str = "LatticeMacSessionObserver";
    }

    impl DeclaredClass for SessionObserver {
        type Ivars = ObserverIvars;
    }

    unsafe impl SessionObserver {
        #[method(handleSessionNotification:)]
        fn handle_session_notification(&self, notification: Option<&NSNotification>) {
            let Some(notification) = notification else {
                return;
            };
            autoreleasepool(|_| {
                let name = unsafe { catch(AssertUnwindSafe(|| notification.name().to_string())) };
                match name {
                    Ok(name) => {
                        if let Some(event) = classify_notification(&name) {
                            self.ivars().watch.event(event);
                            self.ivars().stop.wake();
                        }
                    }
                    Err(_) => {
                        self.ivars().watch.event(SessionEvent::WillPowerOff);
                        self.ivars().stop.wake();
                    }
                }
            });
        }
    }

    unsafe impl NSObjectProtocol for SessionObserver {}
);

impl SessionObserver {
    fn new(watch: Arc<Watch>, stop: Arc<Stop>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(ObserverIvars { watch, stop });
        unsafe { msg_send_id![super(this), init] }
    }
}

struct Subscriptions {
    observer: Retained<SessionObserver>,
}

impl Subscriptions {
    fn register(watch: Arc<Watch>, stop: Arc<Stop>) -> io::Result<Self> {
        autoreleasepool(|_| {
            let result = unsafe {
                catch(AssertUnwindSafe(|| {
                    let observer = SessionObserver::new(watch, stop);
                    let observer_obj: &AnyObject = &observer;
                    let selector = sel!(handleSessionNotification:);

                    let distributed = NSDistributedNotificationCenter::defaultCenter();
                    for name in [
                        ns_string!("com.apple.screenIsLocked"),
                        ns_string!("com.apple.screenIsUnlocked"),
                    ] {
                        distributed.addObserver_selector_name_object_suspensionBehavior(
                            observer_obj,
                            selector,
                            Some(name),
                            None,
                            NSNotificationSuspensionBehavior::DeliverImmediately,
                        );
                    }

                    let workspace_center = NSWorkspace::sharedWorkspace().notificationCenter();
                    let workspace_names = [
                        NSWorkspaceWillSleepNotification,
                        NSWorkspaceDidWakeNotification,
                        NSWorkspaceScreensDidSleepNotification,
                        NSWorkspaceScreensDidWakeNotification,
                        NSWorkspaceSessionDidResignActiveNotification,
                        NSWorkspaceSessionDidBecomeActiveNotification,
                        NSWorkspaceWillPowerOffNotification,
                    ];
                    for name in workspace_names {
                        workspace_center.addObserver_selector_name_object(
                            observer_obj,
                            selector,
                            Some(name),
                            None,
                        );
                    }

                    Self { observer }
                }))
            };
            result.map_err(|_| io::Error::other("macOS session notification registration threw"))
        })
    }
}

impl Drop for Subscriptions {
    fn drop(&mut self) {
        autoreleasepool(|_| {
            let observer_obj: &AnyObject = &self.observer;
            let _ = unsafe {
                catch(AssertUnwindSafe(|| {
                    let distributed = NSDistributedNotificationCenter::defaultCenter();
                    distributed.removeObserver(observer_obj);
                    let workspace_center = NSWorkspace::sharedWorkspace().notificationCenter();
                    workspace_center.removeObserver(observer_obj);
                }))
            };
        });
    }
}

struct PowerContext {
    root_port: AtomicU32,
    watch: Arc<Watch>,
    stop: Arc<Stop>,
}

unsafe extern "C" fn power_callback(
    refcon: *mut c_void,
    _service: IOService,
    message_type: u32,
    message_argument: *mut c_void,
) {
    if refcon.is_null() {
        return;
    }
    let ctx = unsafe { &*(refcon as *const PowerContext) };
    if iokit_requires_power_ack(message_type) {
        let port = ctx.root_port.load(Ordering::Acquire);
        if port != 0 {
            unsafe {
                IOAllowPowerChange(port, message_argument as isize);
            }
        }
    }
    if let Some(event) = classify_iokit_power_message(message_type) {
        ctx.watch.event(event);
        ctx.stop.wake();
    }
}

struct PowerRegistration {
    run_loop: CFRunLoopRef,
    source: CFRunLoopSourceRef,
    port: IONotificationPortRef,
    notifier: IOObject,
    root_port: IOConnect,
    context: *mut PowerContext,
}

impl PowerRegistration {
    fn register(watch: Arc<Watch>, stop: Arc<Stop>) -> io::Result<Self> {
        let context = Box::into_raw(Box::new(PowerContext {
            root_port: AtomicU32::new(0),
            watch,
            stop,
        }));
        let mut port: IONotificationPortRef = null_mut();
        let mut notifier: IOObject = 0;
        let root_port = unsafe {
            IORegisterForSystemPower(context.cast(), &mut port, power_callback, &mut notifier)
        };
        if root_port == 0 || port.is_null() || notifier == 0 {
            unsafe {
                if notifier != 0 {
                    IODeregisterForSystemPower(&mut notifier);
                }
                if !port.is_null() {
                    IONotificationPortDestroy(port);
                }
                if root_port != 0 {
                    IOServiceClose(root_port);
                }
                drop(Box::from_raw(context));
            }
            return Err(io::Error::other("IORegisterForSystemPower failed"));
        }
        unsafe {
            (*context).root_port.store(root_port, Ordering::Release);
        }
        let source = unsafe { IONotificationPortGetRunLoopSource(port) };
        if source.is_null() {
            unsafe {
                IODeregisterForSystemPower(&mut notifier);
                IONotificationPortDestroy(port);
                IOServiceClose(root_port);
                drop(Box::from_raw(context));
            }
            return Err(io::Error::other(
                "IONotificationPortGetRunLoopSource failed",
            ));
        }
        let run_loop = unsafe { CFRunLoopGetCurrent() };
        unsafe {
            CFRunLoopAddSource(run_loop, source, kCFRunLoopDefaultMode);
        }
        Ok(Self {
            run_loop,
            source,
            port,
            notifier,
            root_port,
            context,
        })
    }
}

impl Drop for PowerRegistration {
    fn drop(&mut self) {
        unsafe {
            CFRunLoopRemoveSource(self.run_loop, self.source, kCFRunLoopDefaultMode);
            IODeregisterForSystemPower(&mut self.notifier);
            IONotificationPortDestroy(self.port);
            IOServiceClose(self.root_port);
            drop(Box::from_raw(self.context));
        }
    }
}

pub(super) fn listen(
    source: HostSession,
    stop: &Arc<Stop>,
    ready: &SyncSender<io::Result<()>>,
) -> io::Result<()> {
    let watch = Arc::new(Watch::new(source.0.clone()));
    let handle = RunLoopHandle::current()?;
    let _clear = StopClearGuard(stop);
    if !stop.attach(handle) {
        return Ok(());
    }
    let _power = PowerRegistration::register(watch.clone(), stop.clone())?;
    let _subscriptions = Subscriptions::register(watch.clone(), stop.clone())?;
    watch.refresh(active)?;
    if ready.send(Ok(())).is_err() {
        return Ok(());
    }
    pump(&watch, stop, active)
}

fn pump(watch: &Watch, stop: &Stop, mut query: impl FnMut() -> io::Result<bool>) -> io::Result<()> {
    let mut next_check = Instant::now() + POLL_INTERVAL;
    while !stop.is_stopped() {
        if watch.is_dirty() || Instant::now() >= next_check {
            watch.refresh(&mut query)?;
            next_check = Instant::now() + POLL_INTERVAL;
            continue;
        }
        let remaining = next_check.saturating_duration_since(Instant::now());
        let wait = remaining.as_secs_f64().max(0.05);
        let outcome =
            autoreleasepool(|_| unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, wait, 1) });
        if outcome == CF_RUN_LOOP_RUN_FINISHED && !stop.is_stopped() && !watch.is_dirty() {
            std::thread::sleep(remaining.min(Duration::from_millis(50)));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::session::{HostState, Monitor};

    #[test]
    fn real_observer_and_run_loop_receive_lock_and_exit_cleanly_on_stop() {
        let (monitor, _source) = Monitor::from_host(HostState::Active);
        let watch = Arc::new(Watch::new(monitor.gate()));
        let stop = Arc::new(Stop::new());
        let cancel = stop.clone();
        let watch_thread = watch.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);

        let listener = std::thread::spawn(move || {
            let handle = RunLoopHandle::current().unwrap();
            let _clear = StopClearGuard(&cancel);
            assert!(cancel.attach(handle));
            let _power = PowerRegistration::register(watch_thread.clone(), cancel.clone()).unwrap();
            let _subs = Subscriptions::register(watch_thread.clone(), cancel.clone()).unwrap();
            watch_thread.refresh(|| Ok(true)).unwrap();
            ready_tx.send(()).unwrap();
            pump(&watch_thread, &cancel, || Ok(true)).unwrap();
        });

        ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let observer = SessionObserver::new(watch.clone(), stop.clone());
        let lock_note = unsafe {
            NSNotification::notificationWithName_object(
                ns_string!("com.apple.screenIsLocked"),
                None,
            )
        };
        let _: () = unsafe { objc2::msg_send![&observer, handleSessionNotification: &*lock_note] };
        assert!(monitor.take() && monitor.blocked());

        stop.signal();
        listener.join().unwrap();
    }
}
