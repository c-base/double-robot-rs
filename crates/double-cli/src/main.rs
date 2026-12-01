#[cfg(target_os = "macos")]
mod robot;
#[cfg(target_os = "macos")]
mod teleop;

use std::process::ExitCode;

use double_proto::{Message, Request};
use drcom::Decoder;

const USAGE: &str = "\
usage:
  double encode status|version   print wire hex for a request
  double decode <hex>...         decode wire hex captured from the link
  double devices                 list paired Bluetooth devices (macOS)
  double info [address]          connect and print version and status (macOS)
  double kickstand retract|deploy [address]
                                 move the kickstands, print state (macOS). MOVES THE ROBOT
  double drive <drive> <turn> <seconds> [address]
                                 drive briefly, then stop (macOS). MOVES THE ROBOT
  double teleop [address]        drive from the keyboard (macOS). MOVES THE ROBOT";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("encode") => encode(&args[1..]),
        Some("decode") => decode(&args[1..]),
        #[cfg(target_os = "macos")]
        Some("devices") => robot::devices(),
        #[cfg(target_os = "macos")]
        Some("info") => robot::info(&args[1..]),
        #[cfg(target_os = "macos")]
        Some("drive") => robot::drive(&args[1..]),
        #[cfg(target_os = "macos")]
        Some("kickstand") => robot::kickstand(&args[1..]),
        #[cfg(target_os = "macos")]
        Some("teleop") => teleop::teleop(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::FAILURE
        }
    }
}

fn encode(args: &[String]) -> ExitCode {
    let request = match args {
        [r] if r == "status" => Request::Status,
        [r] if r == "version" => Request::Version,
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let wire = request.packet().encode();
    println!("{}", hex(&wire, ""));
    ExitCode::SUCCESS
}

fn decode(args: &[String]) -> ExitCode {
    let digits: String = args
        .concat()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let Some(wire) = parse_hex(&digits) else {
        eprintln!("not valid hex");
        return ExitCode::FAILURE;
    };
    for result in Decoder::new().push(&wire) {
        match result {
            Ok(packet) => {
                println!(
                    "ack={:?} cmd={:#04x} data=[{}]",
                    packet.ack_type,
                    packet.command,
                    hex(&packet.data, " ")
                );
                match Message::parse(&packet) {
                    Ok(Message::Other(_)) => {}
                    Ok(message) => println!("  {message:?}"),
                    Err(e) => println!("  {e}"),
                }
            }
            Err(e) => println!("error: {e}"),
        }
    }
    ExitCode::SUCCESS
}

fn parse_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

fn hex(bytes: &[u8], sep: &str) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(sep)
}
