//! Commands that talk to a real robot over Bluetooth.

use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use double_bt_macos::{DRCOM_CHANNEL, RfcommLink, paired_devices};
use double_proto::Motion;
use double_session::Session;

pub const REPLY_TIMEOUT: Duration = Duration::from_secs(3);
/// The SDK's drive timer interval, from `-[DRDouble init]`.
pub const DRIVE_TICK: Duration = Duration::from_millis(200);
/// How long to keep sending stop after a drive.
pub const STOP_FOR: Duration = Duration::from_secs(1);
/// Limits for `double drive` while the protocol is new to us.
const MAX_AXIS: f32 = 0.5;
const MAX_DRIVE_SECS: f64 = 2.0;

pub fn devices() -> ExitCode {
    for device in paired_devices() {
        println!("{}  {}", device.address, device.name);
    }
    ExitCode::SUCCESS
}

/// `double info [address]`: connect, then request version and status.
pub fn info(args: &[String]) -> ExitCode {
    double_bt_macos::run(|| report(info_on_worker(args)))
}

fn info_on_worker(args: &[String]) -> Result<(), String> {
    let mut session = connect(args)?;
    let version = session
        .request_version(REPLY_TIMEOUT)
        .map_err(|e| e.to_string())?;
    println!("{version:?}");
    let status = session
        .request_status(REPLY_TIMEOUT)
        .map_err(|e| e.to_string())?;
    println!("{status:?}");
    Ok(())
}

/// `double kickstand retract|deploy [address]`: send the command, then print
/// the raw kickstand state every 500 ms for 6 s.
pub fn kickstand(args: &[String]) -> ExitCode {
    let (motion, rest) = match args {
        [m, rest @ ..] if m == "retract" => (Motion::RetractKickstand, rest),
        [m, rest @ ..] if m == "deploy" => (Motion::DeployKickstand, rest),
        _ => {
            eprintln!("usage: double kickstand retract|deploy [address]");
            return ExitCode::FAILURE;
        }
    };
    double_bt_macos::run(|| report(kickstand_on_worker(motion, rest)))
}

fn kickstand_on_worker(motion: Motion, args: &[String]) -> Result<(), String> {
    let mut session = connect(args)?;
    let version = session
        .request_version(REPLY_TIMEOUT)
        .map_err(|e| e.to_string())?;
    if version.firmware == 0 {
        return Err(format!(
            "robot reports firmware 0, so the main firmware isn't running. {version:?}"
        ));
    }
    let t0 = Instant::now();
    let print_status = |session: &mut Session<RfcommLink>| -> Result<(), String> {
        let s = session
            .request_status(REPLY_TIMEOUT)
            .map_err(|e| e.to_string())?;
        println!(
            "{:5.1}s kickstand={:?} ({}) raw={:?}",
            t0.elapsed().as_secs_f64(),
            s.kickstand(),
            s.kickstand_raw,
            s.raw
        );
        Ok(())
    };
    print_status(&mut session)?;
    eprintln!("sending {motion:?}");
    session.send(motion.packet()).map_err(|e| e.to_string())?;
    while t0.elapsed() < Duration::from_secs(6) {
        session
            .pump(Duration::from_millis(500))
            .map_err(|e| e.to_string())?;
        print_status(&mut session)?;
    }
    Ok(())
}

/// `double drive <drive> <turn> <seconds> [address]`: drive for a short time,
/// then send stop.
pub fn drive(args: &[String]) -> ExitCode {
    let Some((drive, turn, secs, rest)) = parse_drive_args(args) else {
        eprintln!(
            "usage: double drive <drive> <turn> <seconds> [address]\n\
             drive and turn are -{MAX_AXIS} to {MAX_AXIS}, seconds at most {MAX_DRIVE_SECS}"
        );
        return ExitCode::FAILURE;
    };

    let interrupted = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&interrupted);
    if let Err(e) = ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst)) {
        eprintln!("can't install Ctrl-C handler: {e}");
        return ExitCode::FAILURE;
    }

    double_bt_macos::run(|| report(drive_on_worker(drive, turn, secs, rest, &interrupted)))
}

fn parse_drive_args(args: &[String]) -> Option<(f32, f32, f64, &[String])> {
    let [drive, turn, secs, rest @ ..] = args else {
        return None;
    };
    let drive: f32 = drive.parse().ok()?;
    let turn: f32 = turn.parse().ok()?;
    let secs: f64 = secs.parse().ok()?;
    let in_range = |v: f32| v.abs() <= MAX_AXIS;
    (in_range(drive) && in_range(turn) && secs > 0.0 && secs <= MAX_DRIVE_SECS)
        .then_some((drive, turn, secs, rest))
}

fn drive_on_worker(
    mut drive: f32,
    turn: f32,
    secs: f64,
    args: &[String],
    interrupted: &AtomicBool,
) -> Result<(), String> {
    let mut session = connect(args)?;

    let version = session
        .request_version(REPLY_TIMEOUT)
        .map_err(|e| e.to_string())?;
    if version.firmware == 0 {
        return Err(format!(
            "robot reports firmware 0, so the main firmware isn't running. Not driving. {version:?}"
        ));
    }
    let status = session
        .request_status(REPLY_TIMEOUT)
        .map_err(|e| e.to_string())?;
    eprintln!("{status:?}");
    if status.pole_percent > 50 {
        // Same as the SDK: half speed with the pole raised.
        drive *= 0.5;
    }

    eprintln!("driving drive={drive} turn={turn} for {secs}s");
    let drive_result = drive_for(
        &mut session,
        Motion::Drive { drive, turn },
        Duration::from_secs_f64(secs),
        interrupted,
    );
    eprintln!("stopping");
    let stop_result = drive_for(
        &mut session,
        Motion::STOP,
        STOP_FOR,
        &AtomicBool::new(false),
    );
    drive_result.and(stop_result).map_err(|e| e.to_string())
}

/// Sends `motion` every [`DRIVE_TICK`] for `duration`, handling replies in
/// between. Returns early when `interrupted` is set.
pub fn drive_for(
    session: &mut Session<RfcommLink>,
    motion: Motion,
    duration: Duration,
    interrupted: &AtomicBool,
) -> Result<(), double_session::Error> {
    let end = Instant::now() + duration;
    let mut next_tick = Instant::now();
    while Instant::now() < end && !interrupted.load(Ordering::SeqCst) {
        session.send(motion.packet())?;
        next_tick += DRIVE_TICK;
        session.pump(next_tick.saturating_duration_since(Instant::now()))?;
    }
    Ok(())
}

pub fn connect(args: &[String]) -> Result<Session<RfcommLink>, String> {
    let address = resolve_address(args).ok_or(
        "no robot address: pass one, set DOUBLE_ADDRESS, or pair a device named \"Double ...\"",
    )?;
    let t0 = Instant::now();
    eprintln!("connecting to {address} on RFCOMM channel {DRCOM_CHANNEL}...");
    let mut link =
        RfcommLink::open(&address, DRCOM_CHANNEL).map_err(|e| format!("open failed: {e}"))?;
    link.set_read_timeout(Some(Duration::from_millis(50)));
    eprintln!("connected in {:.1}s", t0.elapsed().as_secs_f64());
    Ok(Session::new(link))
}

pub fn report(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn resolve_address(args: &[String]) -> Option<String> {
    if let [address] = args {
        return Some(address.clone());
    }
    if let Ok(address) = std::env::var("DOUBLE_ADDRESS") {
        return Some(address);
    }
    paired_devices()
        .into_iter()
        .find(|d| d.name.starts_with("Double "))
        .map(|d| d.address)
}
