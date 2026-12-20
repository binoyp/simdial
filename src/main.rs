//! SimDial: a desktop phone for USB and UART cellular modems.

mod assets;
mod audio;
mod config;
mod history;
mod modem;
mod ui;

use modem::{DeviceKind, DeviceSettings, Event};
use std::time::{Duration, Instant};

const HELP: &str = "\
SimDial - a desktop phone for USB and UART cellular modems

Usage: simdial [OPTIONS]
       simdial probe [--demo]

Options:
  --demo             Use simulated modems instead of hardware
  --view <NAME>      Start on keypad, recents, advanced or console
  --device <NAME>    Start with sim7600 or a6 selected
  -h, --help         Show this help
  -V, --version      Show the version

Commands:
  probe              Connect to each board without opening a window and
                     print what it reports for a few seconds

Supported boards: SIMCom SIM7600G-H (LTE, audio through this computer)
                  Ai-Thinker A6 (GSM, audio on the module's headset jack)";

/// Connects to each board without the window and prints what it reports.
fn probe(demo: bool) {
    let config = config::Config::load();
    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    let _handles = [
        modem::spawn(DeviceKind::Sim7600, DeviceSettings::Sim7600(config.sim7600.clone()), demo, tx.clone()),
        modem::spawn(DeviceKind::A6, DeviceSettings::A6(config.a6.clone()), demo, tx),
    ];
    let end = Instant::now() + Duration::from_secs(6);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
        while let Ok((kind, event)) = rx.try_recv() {
            match event {
                Event::Log(entry) => println!("[{}] {:?}: {}", kind.name(), entry.kind, entry.text),
                Event::Status(status) => println!(
                    "[{}] {} ({})",
                    kind.name(),
                    status.summary(),
                    if status.detail.is_empty() { &status.port } else { &status.detail }
                ),
                other => println!("[{}] {:?}", kind.name(), other),
            }
        }
    }
}

/// Asks fontconfig for the system's default font of a kind, such as "sans-serif".
fn system_font(kind: &str, fallback: &str) -> String {
    std::process::Command::new("fc-match")
        .args(["-f", "%{family[0]}", kind])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

fn value_of<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{HELP}");
        return;
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("simdial {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let demo = args.iter().any(|a| a == "--demo");
    if args.first().map(String::as_str) == Some("probe") {
        probe(demo);
        return;
    }

    let view = match value_of(&args, "--view") {
        Some(name) => ui::View::parse(name).unwrap_or_else(|| {
            eprintln!("simdial: unknown view '{name}' (use keypad, recents, advanced or console)");
            std::process::exit(2);
        }),
        None => ui::View::Keypad,
    };
    let device = match value_of(&args, "--device").map(str::to_lowercase).as_deref() {
        None | Some("sim7600") => DeviceKind::Sim7600,
        Some("a6") => DeviceKind::A6,
        Some(other) => {
            eprintln!("simdial: unknown device '{other}' (use sim7600 or a6)");
            std::process::exit(2);
        }
    };

    let launch = ui::Launch {
        demo,
        view,
        device,
        ui_font: system_font("sans-serif", "sans-serif").into(),
        mono_font: system_font("monospace", "monospace").into(),
    };
    gpui_platform::application().with_assets(assets::Assets).run(move |cx| ui::open(launch, cx));
}
