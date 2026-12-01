//! `double teleop [address]`: drive the robot from the keyboard.
//!
//! Drive keys only count while held. Terminals that speak the kitty keyboard
//! protocol (Ghostty, kitty, WezTerm, recent iTerm2) report key release, so
//! the robot stops the moment a key comes up. Other terminals only repeat the
//! last key pressed, so a key counts as held until [`HOLD_FOR`] after its last
//! repeat, and only one drive key works at a time.

use std::collections::HashMap;
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crossterm::event::{
    self, DisableFocusChange, EnableFocusChange, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::{cursor, execute, queue, style::Print, terminal};
use double_bt_macos::RfcommLink;
use double_proto::{Kickstand, Message, Motion, Request, Status};
use double_session::{Error, Session};

use crate::robot::{DRIVE_TICK, REPLY_TIMEOUT, STOP_FOR, connect, drive_for, report};

/// Fallback for terminals without release events. Longer than macOS's
/// default initial key repeat delay.
const HOLD_FOR: Duration = Duration::from_millis(600);
const STATUS_EVERY: Duration = Duration::from_secs(1);
const SPEED_START: f32 = 0.3;
const SPEED_STEP: f32 = 0.1;
const SPEED_MIN: f32 = 0.1;
const SPEED_MAX: f32 = 1.0;

const HELP: &str = "\
w a s d / arrows  drive while held      space  stop
- / +             speed                 u      stand up (retract kickstands)
r / f             pole up / down (held) p      park (deploy kickstands)
q / esc / ctrl-c  stop and quit";

pub fn teleop(args: &[String]) -> ExitCode {
    double_bt_macos::run(|| report(teleop_on_worker(args)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Control {
    Forward,
    Back,
    Left,
    Right,
    PoleUp,
    PoleDown,
}

impl Control {
    fn from_key(code: KeyCode) -> Option<Self> {
        Some(match code {
            KeyCode::Up => Self::Forward,
            KeyCode::Down => Self::Back,
            KeyCode::Left => Self::Left,
            KeyCode::Right => Self::Right,
            KeyCode::Char(c) => match c.to_ascii_lowercase() {
                'w' => Self::Forward,
                's' => Self::Back,
                'a' => Self::Left,
                'd' => Self::Right,
                'r' => Self::PoleUp,
                'f' => Self::PoleDown,
                _ => return None,
            },
            _ => return None,
        })
    }
}

/// Which controls are held right now.
struct Keys {
    release_events: bool,
    last_seen: HashMap<Control, Instant>,
}

impl Keys {
    fn press(&mut self, control: Control, now: Instant) {
        self.last_seen.insert(control, now);
    }

    fn release(&mut self, control: Control) {
        self.last_seen.remove(&control);
    }

    fn clear(&mut self) {
        self.last_seen.clear();
    }

    fn held(&self, control: Control, now: Instant) -> bool {
        self.last_seen
            .get(&control)
            .is_some_and(|&t| self.release_events || now.duration_since(t) < HOLD_FOR)
    }

    /// -1, 0 or 1.
    fn axis(&self, plus: Control, minus: Control, now: Instant) -> f32 {
        f32::from(i8::from(self.held(plus, now)) - i8::from(self.held(minus, now)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pole {
    Still,
    Up,
    Down,
}

/// Restores the terminal on drop, panics included.
struct RawTerminal {
    enhanced: bool,
}

impl RawTerminal {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let enhanced = terminal::supports_keyboard_enhancement().unwrap_or(false);
        let mut out = io::stdout();
        if enhanced {
            execute!(
                out,
                PushKeyboardEnhancementFlags(
                    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                        | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                )
            )?;
        }
        execute!(out, EnableFocusChange, cursor::Hide)?;
        Ok(Self { enhanced })
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        let mut out = io::stdout();
        if self.enhanced {
            let _ = execute!(out, PopKeyboardEnhancementFlags);
        }
        let _ = execute!(out, DisableFocusChange, cursor::Show, Print("\r\n"));
        let _ = terminal::disable_raw_mode();
    }
}

/// Prints a line above the status line. Raw mode needs `\r\n`.
fn log(line: &str) {
    let mut out = io::stdout();
    let _ = queue!(
        out,
        cursor::MoveToColumn(0),
        terminal::Clear(terminal::ClearType::CurrentLine),
        Print(line.replace('\n', "\r\n")),
        Print("\r\n"),
    );
    let _ = out.flush();
}

fn draw(line: &str) {
    let mut out = io::stdout();
    let _ = queue!(
        out,
        cursor::MoveToColumn(0),
        terminal::Clear(terminal::ClearType::CurrentLine),
        Print(line),
    );
    let _ = out.flush();
}

struct Teleop {
    session: Session<RfcommLink>,
    keys: Keys,
    speed: f32,
    pole: Pole,
    status: Status,
}

enum Flow {
    Continue,
    Quit,
}

fn teleop_on_worker(args: &[String]) -> Result<(), String> {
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

    let term = RawTerminal::enter().map_err(|e| format!("can't set up the terminal: {e}"))?;
    log(HELP);
    if !term.enhanced {
        log(
            "this terminal doesn't report key release: keys stay held briefly after you let go, one drive key at a time",
        );
    }

    let mut teleop = Teleop {
        session,
        keys: Keys {
            release_events: term.enhanced,
            last_seen: HashMap::new(),
        },
        speed: SPEED_START,
        pole: Pole::Still,
        status,
    };
    let result = teleop.run();

    // Stop no matter how the loop ended. If the link is gone this fails too,
    // and the robot is on its own.
    draw("stopping");
    let mut stop = drive_for(
        &mut teleop.session,
        Motion::STOP,
        STOP_FOR,
        &AtomicBool::new(false),
    );
    if teleop.pole != Pole::Still {
        stop = stop.and(teleop.session.send(Motion::PoleStop.packet()));
        stop = stop.and(teleop.session.pump(Duration::from_millis(500)));
    }
    drop(term);
    result.and(stop.map_err(|e| e.to_string()))
}

impl Teleop {
    fn run(&mut self) -> Result<(), String> {
        let mut next_tick = Instant::now();
        let mut next_status = Instant::now();
        loop {
            if event::poll(Duration::from_millis(10)).map_err(|e| e.to_string())? {
                // Drain everything queued before acting on it.
                while event::poll(Duration::ZERO).map_err(|e| e.to_string())? {
                    let event = event::read().map_err(|e| e.to_string())?;
                    if let Flow::Quit = self.on_event(&event)? {
                        return Ok(());
                    }
                }
            }

            let now = Instant::now();
            if now >= next_tick {
                self.tick(now)?;
                next_tick += DRIVE_TICK;
                if next_tick < now {
                    next_tick = now + DRIVE_TICK;
                }
            }
            if now >= next_status {
                self.session
                    .send(Request::Status.packet())
                    .map_err(|e| e.to_string())?;
                next_status = now + STATUS_EVERY;
            }

            match self.session.recv(Duration::from_millis(10)) {
                Ok(Message::Status(s)) => self.status = s,
                Ok(_) | Err(Error::Timeout | Error::Decode(_) | Error::Parse(_)) => {}
                Err(e @ Error::NoAck { .. }) => log(&e.to_string()),
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    fn on_event(&mut self, event: &Event) -> Result<Flow, String> {
        let now = Instant::now();
        match event {
            Event::FocusLost => {
                self.keys.clear();
                Ok(Flow::Continue)
            }
            Event::Key(key) => self.on_key(key, now),
            _ => Ok(Flow::Continue),
        }
    }

    fn on_key(&mut self, key: &KeyEvent, now: Instant) -> Result<Flow, String> {
        let pressed = key.kind != KeyEventKind::Release;
        let ctrl_c =
            key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c');
        if pressed && (ctrl_c || matches!(key.code, KeyCode::Esc | KeyCode::Char('q' | 'Q'))) {
            return Ok(Flow::Quit);
        }
        if let Some(control) = Control::from_key(key.code) {
            if pressed {
                self.keys.press(control, now);
            } else {
                self.keys.release(control);
            }
            return Ok(Flow::Continue);
        }
        if key.kind == KeyEventKind::Release {
            return Ok(Flow::Continue);
        }
        let KeyCode::Char(c) = key.code else {
            return Ok(Flow::Continue);
        };
        match c.to_ascii_lowercase() {
            ' ' => self.keys.clear(),
            '-' | '_' => self.speed = (self.speed - SPEED_STEP).max(SPEED_MIN),
            '=' | '+' => self.speed = (self.speed + SPEED_STEP).min(SPEED_MAX),
            'u' if key.kind == KeyEventKind::Press => {
                log("standing up");
                self.send(Motion::RetractKickstand)?;
            }
            'p' if key.kind == KeyEventKind::Press => {
                log("parking");
                self.send(Motion::DeployKickstand)?;
            }
            _ => {}
        }
        Ok(Flow::Continue)
    }

    fn tick(&mut self, now: Instant) -> Result<(), String> {
        let mut drive = self.keys.axis(Control::Forward, Control::Back, now) * self.speed;
        let turn = self.keys.axis(Control::Right, Control::Left, now) * self.speed;
        if self.status.pole_percent > 50 {
            // Same as the SDK: half speed with the pole raised.
            drive *= 0.5;
        }
        self.send(Motion::Drive { drive, turn })?;

        let pole = match self.keys.axis(Control::PoleUp, Control::PoleDown, now) {
            v if v > 0.0 => Pole::Up,
            v if v < 0.0 => Pole::Down,
            _ => Pole::Still,
        };
        if pole != self.pole {
            self.send(match pole {
                Pole::Up => Motion::PoleUp,
                Pole::Down => Motion::PoleDown,
                Pole::Still => Motion::PoleStop,
            })?;
            self.pole = pole;
        }

        let s = &self.status;
        let kickstand = s.kickstand();
        let hint = if kickstand == Kickstand::Deployed {
            "  (parked, press u to stand up)"
        } else {
            ""
        };
        draw(&format!(
            "drive {drive:+.2} turn {turn:+.2} speed {:.1} pole {:?} | battery {}% pole {}% kickstand {kickstand:?}{hint}",
            self.speed, self.pole, s.battery_percent, s.pole_percent,
        ));
        Ok(())
    }

    fn send(&mut self, motion: Motion) -> Result<(), String> {
        self.session
            .send(motion.packet())
            .map_err(|e| e.to_string())
    }
}
