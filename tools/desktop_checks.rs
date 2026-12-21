use std::{
    env,
    fs::File,
    io::{self, BufRead, IsTerminal, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

#[derive(Clone, Copy, PartialEq)]
enum Platform {
    Windows,
    Mac,
}

const WIN: &[(&str, &str)] = &[
    (
        "Custom frame",
        "Did you see one title bar and could you drag, maximize, restore and resize the window?",
    ),
    (
        "Snap",
        "On Windows 11 with Snap Layouts enabled, did hovering over Maximize show layouts?",
    ),
    (
        "Scaling",
        "After moving between monitors at different scales, did the frame and buttons still fit and work?",
    ),
    (
        "Narrator",
        "Did Narrator announce the controls and stop offering old login controls after lock?",
    ),
    (
        "Clipboard history",
        "With clipboard history on, did the fictional password stay out of Win+V?",
    ),
    (
        "Win+L",
        "After Win+L and sign-in, was the preview locked with the draft gone?",
    ),
    (
        "Sleep",
        "After sleep and wake, was the preview locked with the draft gone?",
    ),
];
const MAC: &[(&str, &str)] = &[
    (
        "Window controls",
        "Did one set of window controls appear and work?",
    ),
    (
        "Keyboard",
        "Did Command+K, selection, cut and paste work with accented text and emoji?",
    ),
    (
        "VoiceOver",
        "Did VoiceOver announce the controls without reading the password?",
    ),
    (
        "Manual lock",
        "Did Command+L discard the draft and lock the preview?",
    ),
    (
        "Reduced motion",
        "Did the preview respect Reduce Motion when you returned to it?",
    ),
];
const COMMON: &[(&str, &str)] = &[
    ("Startup", "Did the preview open and show fictional logins?"),
    (
        "Clipboard timeout",
        "Did a copied fictional password clear after 30 seconds?",
    ),
    (
        "Clipboard lock",
        "Did locking the preview clear a newly copied fictional password?",
    ),
    (
        "Clipboard replacement",
        "Did a newer copy from another app survive locking the preview?",
    ),
    ("Close", "Did the preview close normally?"),
];

#[derive(Default)]
struct Report {
    lines: Vec<String>,
    failed: bool,
    missing: bool,
}

impl Report {
    fn check(&mut self, label: &str, result: Option<bool>) {
        let verdict = match result {
            Some(true) => "passed",
            Some(false) => {
                self.failed = true;
                "failed"
            }
            None => {
                self.missing = true;
                "not tested"
            }
        };
        self.lines.push(format!("{label}: {verdict}"));
    }

    fn text(&self) -> String {
        let status = if self.failed {
            "Failures reported"
        } else if self.missing {
            "Incomplete"
        } else {
            "All listed checks passed"
        };
        format!("{}\n{status}\n", self.lines.join("\n"))
    }
}

fn save(folder: &Path, text: &str) -> io::Result<PathBuf> {
    for n in 1..=999 {
        let path = folder.join(format!("Lattice results {n}.txt"));
        match File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(text.as_bytes())?;
                file.sync_all()?;
                return Ok(path);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn renderer(output: &[u8]) -> Option<&'static str> {
    let line = std::str::from_utf8(output)
        .ok()?
        .trim()
        .strip_prefix("Presented frames using [")?
        .strip_suffix(']')?;
    let frames: Vec<_> = line.split(", ").collect();
    if frames.len() < 2
        || frames
            .iter()
            .any(|&v| !matches!(v, "Vulkan" | "DirectX12" | "Metal" | "Cpu"))
    {
        return None;
    }
    if frames.contains(&"Cpu") {
        return Some("CPU fallback");
    }
    if frames.iter().any(|&v| v != frames[0]) {
        return None;
    }
    match frames[0] {
        "Vulkan" => Some("Vulkan"),
        "DirectX12" => Some("DirectX 12"),
        "Metal" => Some("Metal"),
        _ => None,
    }
}

fn ask(input: &mut impl BufRead, question: &str) -> io::Result<String> {
    print!("{question} ");
    io::stdout().flush()?;
    let mut line = String::new();
    input.read_line(&mut line)?;
    Ok(line.trim().to_ascii_lowercase())
}

fn os_version(value: &str) -> Option<&str> {
    let parts: Vec<_> = value.trim().split('.').collect();
    ((2..=4).contains(&parts.len())
        && parts
            .iter()
            .all(|p| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit())))
    .then_some(value.trim())
}

fn probe(app: &Path, args: &[&str]) -> Option<bool> {
    Command::new(app)
        .args(args)
        .stdin(Stdio::null())
        .status()
        .ok()
        .map(|status| status.success())
}

fn run(
    folder: &Path,
    platform: Platform,
    build: &str,
    input: &mut impl BufRead,
) -> io::Result<Report> {
    if build.len() != 40 || !build.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let win = platform == Platform::Windows;
    let mut report = Report::default();
    let os = if win { "Windows" } else { "macOS" };
    report.lines.push(format!(
        "Lattice preview {build}\n{os} / {}",
        env::consts::ARCH
    ));
    println!(
        "Use fictional input only. These checks use the system clipboard. Nothing is uploaded."
    );
    let version = if win {
        ask(
            input,
            "Enter the OS build from winver, for example 26100.1234, or press Enter to skip.",
        )?
    } else {
        Command::new("/usr/bin/sw_vers")
            .arg("-productVersion")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .unwrap_or_default()
    };
    if let Some(value) = os_version(&version) {
        report.lines.push(format!("OS build or version: {value}"));
    } else {
        report.missing = true;
        report.lines.push("OS build or version: unknown".into());
    }
    if !win {
        let chip = match ask(
            input,
            "Mac hardware: A for Apple silicon, I for Intel, Enter if unsure.",
        )?
        .as_str()
        {
            "a" => "Apple silicon",
            "i" => "Intel",
            _ => {
                report.missing = true;
                "unknown"
            }
        };
        report.lines.push(format!("Mac hardware: {chip}"));
        println!(
            "This Mac preview supports manual locking only. It does not monitor sleep or system lock."
        );
    }
    report.lines.push(String::from("Automated checks"));
    let smoke = folder.join(if win {
        "window_smoke.exe"
    } else {
        "window_smoke"
    });
    let graphics = Command::new(smoke).arg("--require-gpu").output().ok();
    let backend = graphics.as_ref().and_then(|o| renderer(&o.stdout));
    println!("Window probe renderer: {}", backend.unwrap_or("unknown"));
    let gpu = graphics.map(|o| {
        o.status.success()
            && matches!(
                (platform, backend),
                (Platform::Windows, Some("Vulkan" | "DirectX 12")) | (Platform::Mac, Some("Metal"))
            )
    });
    report.check("GPU window", gpu);
    report.lines.push(format!(
        "Window probe renderer: {}",
        backend.unwrap_or("unknown")
    ));
    if win {
        let session = folder.join("session_check.exe");
        let startup = probe(&session, &["--startup"]);
        report.check("Monitor startup", startup);
        let observe = if startup == Some(true)
            && ask(
                input,
                "Run the two-minute Win+L check? Type Y to start or press Enter to skip.",
            )? == "y"
        {
            probe(&session, &["--observe"])
        } else {
            None
        };
        report.check("Observed lock and return", observe);
    }
    let checks = COMMON.iter().chain(if win { WIN } else { MAC });
    println!("Check these items in the preview, then close it and return here.");
    for (_, question) in checks.clone() {
        println!("  {question}");
    }
    let preview = if win {
        probe(&folder.join("Sesame Preview.exe"), &[])
    } else {
        probe(
            &folder.join("sesame_preview"),
            &["system", "long-grid", "1000x760"],
        )
    };
    report.check("Preview process", preview);
    report.lines.push("Tester observations".into());
    println!("P means passed, F means failed and Enter means not tested.");
    for (name, question) in checks {
        let result = if preview == Some(true) {
            match ask(input, question)?.as_str() {
                "p" => Some(true),
                "f" => Some(false),
                _ => None,
            }
        } else {
            None
        };
        report.check(name, result);
    }
    Ok(report)
}

fn main() -> ExitCode {
    let platform = match env::consts::OS {
        "windows" => Platform::Windows,
        "macos" => Platform::Mac,
        _ => {
            eprintln!("Run this on native Windows or macOS.");
            return ExitCode::FAILURE;
        }
    };
    if !io::stdin().is_terminal() {
        eprintln!("Open the checker in an interactive terminal.");
        return ExitCode::FAILURE;
    }
    let Ok(exe) = env::current_exe() else {
        return ExitCode::FAILURE;
    };
    let Some(folder) = exe.parent() else {
        return ExitCode::FAILURE;
    };
    let Ok(report) = run(
        folder,
        platform,
        option_env!("LATTICE_CHECK_BUILD").unwrap_or(""),
        &mut io::stdin().lock(),
    ) else {
        eprintln!("The checker could not finish. Use the complete extracted kit.");
        return ExitCode::FAILURE;
    };
    let text = report.text();
    println!("\n{text}");
    match save(folder, &text) {
        Ok(path) => println!(
            "Saved {} beside the checker. Review it before sharing.",
            path.file_name().unwrap().to_string_lossy()
        ),
        Err(_) => {
            eprintln!("Could not save the report. Copy the summary above.");
            return ExitCode::FAILURE;
        }
    }
    if report.failed {
        ExitCode::FAILURE
    } else if report.missing {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    const BUILD: &str = "0123456789abcdef0123456789abcdef01234567";

    struct Kit(PathBuf);
    impl Kit {
        fn new(case: &str) -> Self {
            let path =
                env::temp_dir().join(format!("Fictional checks {} {case}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn command(&self, name: &str, body: &str) {
            let path = self.0.join(name);
            let mut file = File::create_new(&path).unwrap();
            writeln!(file, "#!/bin/sh\n{body}").unwrap();
            file.set_permissions(fs::Permissions::from_mode(0o700))
                .unwrap();
        }

        fn windows(&self) {
            self.command(
                "window_smoke.exe",
                r#"test "$*" = --require-gpu || exit 1
echo 'Presented frames using [Vulkan, Vulkan]'"#,
            );
            self.command(
                "session_check.exe",
                r#"case "$*" in --startup|--observe) exit 0;; *) exit 1;; esac"#,
            );
            self.command("Sesame Preview.exe", r#"test "$#" = 0"#);
        }

        fn report(&self, platform: Platform, answers: &str) -> Report {
            run(&self.0, platform, BUILD, &mut answers.as_bytes()).unwrap()
        }
    }

    impl Drop for Kit {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn windows_report_keeps_probe_and_tester_results_separate() {
        let kit = Kit::new("success");
        kit.windows();
        let report = kit.report(
            Platform::Windows,
            &format!("26100.1234\ny\n{}", "p\n".repeat(12)),
        );
        let text = report.text();
        assert!(!report.failed && !report.missing);
        assert!(text.contains(BUILD) && text.contains("Window probe renderer: Vulkan"));
        assert!(text.contains("Observed lock and return: passed"));
        assert!(text.contains("Narrator: passed") && text.contains("Win+L: passed"));
        let first = save(&kit.0, &text).unwrap();
        let second = save(&kit.0, "other").unwrap();
        assert_ne!(first, second);
        assert_eq!(fs::read_to_string(first).unwrap(), text);
    }

    #[test]
    fn no_free_text_or_false_passes_on_missing_answers() {
        let kit = Kit::new("partial");
        kit.windows();
        let report = kit.report(
            Platform::Windows,
            "fictional answer\n\nf\nfictional answer\n",
        );
        assert!(report.failed && report.missing);
        let text = report.text();
        assert!(text.contains("Startup: failed") && text.contains("Sleep: not tested"));
        assert!(!text.contains("fictional answer"));
        assert!(!text.contains("Observed lock and return: passed"));
        assert!(!text.contains("All listed checks passed"));
        let empty = kit.report(Platform::Windows, "");
        assert!(empty.missing && !empty.failed);
        assert!(run(&kit.0, Platform::Mac, "unknown", &mut io::empty()).is_err());
    }

    #[test]
    fn failed_or_missing_programs_cannot_produce_a_pass() {
        let kit = Kit::new("fail");
        kit.command(
            "window_smoke.exe",
            "echo 'Presented frames using [Vulkan, Vulkan]'\nexit 9",
        );
        kit.command("Sesame Preview.exe", "exit 1");
        let text = kit
            .report(Platform::Windows, "26100.1234\ny\np\np\n")
            .text();
        assert!(text.contains("GPU window: failed") && text.contains("Preview process: failed"));
        assert!(
            text.contains("Monitor startup: not tested") && text.contains("Startup: not tested")
        );
        assert!(!text.contains(": passed"));
    }

    #[test]
    fn mac_checks_use_the_normal_preview_and_never_claim_system_lock() {
        let kit = Kit::new("mac");
        kit.command(
            "window_smoke",
            "echo 'Presented frames using [Metal, Metal]'",
        );
        kit.command(
            "sesame_preview",
            r#"test "$*" = 'system long-grid 1000x760'"#,
        );
        let text = kit
            .report(Platform::Mac, &format!("a\n{}", "p\n".repeat(10)))
            .text();
        assert!(
            text.contains("Mac hardware: Apple silicon") && text.contains("GPU window: passed")
        );
        assert!(text.contains("VoiceOver: passed") && text.contains("Manual lock: passed"));
        assert!(!text.contains("Monitor startup") && !text.contains("Win+L"));
    }

    #[test]
    fn cpu_fallback_and_unavailable_monitors_cannot_pass_even_with_positive_answers() {
        let kit = Kit::new("fallback");
        kit.command(
            "window_smoke.exe",
            "echo 'Presented frames using [Cpu, Cpu]'",
        );
        kit.command("session_check.exe", "exit 1");
        kit.command("Sesame Preview.exe", "exit 0");
        let text = kit
            .report(
                Platform::Windows,
                &format!("26100.1234\n{}", "p\n".repeat(12)),
            )
            .text();
        assert!(
            text.contains("GPU window: failed")
                && text.contains("Window probe renderer: CPU fallback")
        );
        assert!(
            text.contains("Monitor startup: failed")
                && text.contains("Observed lock and return: not tested")
        );
        assert!(text.contains("Sleep: passed") && text.ends_with("Failures reported\n"));
    }

    #[test]
    fn malformed_or_ambiguous_evidence_is_never_a_gpu_pass() {
        for value in [
            "Metal",
            "Vulkan, DirectX12",
            "bogus, bogus",
            "Vulkan, Vulkan]\nextra",
        ] {
            assert_eq!(
                renderer(format!("Presented frames using [{value}]").as_bytes()),
                None
            );
        }
        assert_eq!(
            renderer(b"Presented frames using [DirectX12, DirectX12]\r\n"),
            Some("DirectX 12")
        );
        assert_eq!(
            renderer(b"Presented frames using [Vulkan, Cpu]"),
            Some("CPU fallback")
        );
        for value in ["one.two", "1..2", "1.2\nextra", "123456.1", "1.2.3.4.5"] {
            assert_eq!(os_version(value), None);
        }
    }
}
