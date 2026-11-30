//! Commands that talk to a real robot over Bluetooth.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use double_bt_macos::{DRCOM_CHANNEL, RfcommLink, paired_devices};
use double_session::Session;

const REPLY_TIMEOUT: Duration = Duration::from_secs(3);

pub fn devices() -> ExitCode {
    for device in paired_devices() {
        println!("{}  {}", device.address, device.name);
    }
    ExitCode::SUCCESS
}

/// `double info [address]`: connect, then request version and status.
pub fn info(args: &[String]) -> ExitCode {
    double_bt_macos::run(|| info_on_worker(args))
}

fn info_on_worker(args: &[String]) -> ExitCode {
    let Some(address) = resolve_address(args) else {
        eprintln!(
            "no robot address: pass one, set DOUBLE_ADDRESS, or pair a device named \"Double ...\""
        );
        return ExitCode::FAILURE;
    };

    let t0 = Instant::now();
    eprintln!("connecting to {address} on RFCOMM channel {DRCOM_CHANNEL}...");
    let mut link = match RfcommLink::open(&address, DRCOM_CHANNEL) {
        Ok(link) => link,
        Err(e) => {
            eprintln!("open failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    link.set_read_timeout(Some(Duration::from_millis(50)));
    eprintln!("connected in {:.1}s", t0.elapsed().as_secs_f64());

    let mut session = Session::new(link);
    let result = session
        .request_version(REPLY_TIMEOUT)
        .map(|v| println!("{v:?}"))
        .and_then(|()| session.request_status(REPLY_TIMEOUT))
        .map(|s| println!("{s:?}"));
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
