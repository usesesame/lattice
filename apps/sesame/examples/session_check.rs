use latticeui::{
    css::sheet::Stylesheet,
    layout::FixedAdvance,
    platform::{
        App,
        session::{HostState, Monitor},
    },
    ui::ScheduleError,
};
use sesame_native_ui::{Application, Desktop, Msg, stylist};
use std::time::{Duration, Instant};

fn system() -> Result<Monitor, String> {
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    return Monitor::system().map_err(|error| format!("Session monitoring unavailable: {error}"));
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    Err("This system needs a host session source.".into())
}

fn check(mode: &str) -> Result<(), String> {
    let (monitor, mut source) = match mode {
        "--simulate" => {
            let (monitor, source) = Monitor::from_host(HostState::Active);
            (monitor, Some(source))
        }
        "--startup" | "--observe" => (system()?, None),
        _ => return Err("Choose --startup, --observe or --simulate.".into()),
    };
    let gate = monitor.gate();
    let mut runtime = Application::new(Desktop::overview(false, true, 2))
        .watch_session(monitor)
        .into_runtime(
            stylist(Stylesheet::parse(""), 900., 650., false),
            FixedAdvance,
        );
    let initial = gate
        .generation()
        .ok_or("Start from an active, unlocked desktop.")?;
    if mode != "--startup" {
        let sender = runtime.sender();
        if let Some(host) = &mut source {
            host.notify(HostState::Blocked);
        } else {
            println!("Lock the desktop and unlock it again within two minutes.");
        }
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut blocked = false;
        loop {
            let reset = runtime.pump(Instant::now()).session_reset;
            if reset {
                if runtime.program.page().is_some()
                    || sender.send(Msg::Refresh) != Err(ScheduleError::Closed)
                {
                    return Err("The previous vault session was not retired.".into());
                }
                if gate.generation().is_none() {
                    blocked = true;
                    if let Some(host) = &mut source {
                        host.notify(HostState::Active);
                    }
                } else if blocked && gate.generation().is_some_and(|id| id != initial) {
                    break;
                }
            }
            if Instant::now() >= deadline {
                return Err("No complete block and resume cycle was observed.".into());
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }
    runtime.shutdown();
    if gate.generation().is_some() {
        return Err("A worker permit survived shutdown.".into());
    }
    println!(
        "{}",
        match mode {
            "--startup" => "System monitoring started and shut down.",
            "--simulate" => "The simulated session reset passed.",
            _ => "The desktop session changed and the vault stayed locked.",
        }
    );
    Ok(())
}

fn main() -> std::process::ExitCode {
    let mode = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "--startup".into());
    match check(&mode) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
