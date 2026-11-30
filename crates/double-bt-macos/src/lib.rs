//! Bluetooth RFCOMM link to the original Double, on macOS.
//!
//! The robot's Roving Networks module exposes DRCom directly on RFCOMM
//! channel 1. [`RfcommLink`] opens that channel through IOBluetooth and
//! exposes it as a blocking [`std::io::Read`] + [`std::io::Write`] stream.
//!
//! IOBluetooth only opens RFCOMM channels from the main thread (other threads
//! get `kIOReturnError`) and delivers data through the main run loop. So the
//! program hands its main thread to [`run`], which runs the program's code on
//! a worker thread and serves Bluetooth calls on the main one:
//!
//! ```no_run
//! // In `main`:
//! double_bt_macos::run(|| {
//!     let link = double_bt_macos::RfcommLink::open("00-06-66-68-E3-32", 1);
//!     // ...
//! });
//! ```

#![cfg(target_os = "macos")]
#![allow(unsafe_code)]

mod delegate;

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::panic;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::thread;
use std::time::Duration;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode};
use objc2_foundation::NSString;
use objc2_io_bluetooth::{
    IOBluetoothDevice, IOBluetoothRFCOMMChannel, IOBluetoothRFCOMMChannelDelegate,
};

use delegate::{Delegate, Event};

/// RFCOMM channel that carries DRCom on the original Double.
pub const DRCOM_CHANNEL: u8 = 1;

/// How long the main thread runs its run loop between request checks.
const PUMP_INTERVAL: f64 = 0.005;

/// Requests from [`RfcommLink`]s to the main thread. Set while [`run`] is active.
static MAIN: Mutex<Option<Sender<Request>>> = Mutex::new(None);

type LinkId = u64;

enum Request {
    Open {
        address: String,
        channel: u8,
        events: Sender<Event>,
        reply: SyncSender<io::Result<LinkId>>,
    },
    Write {
        id: LinkId,
        bytes: Vec<u8>,
        reply: SyncSender<io::Result<()>>,
    },
    Close {
        id: LinkId,
    },
}

/// Runs `f` on a worker thread while this thread serves IOBluetooth. Returns
/// what `f` returns, once every link it left open is closed.
///
/// # Panics
///
/// If called off the main thread or while another `run` is active. A panic in
/// `f` is resumed here.
pub fn run<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    assert!(
        MainThreadMarker::new().is_some(),
        "double_bt_macos::run must be called from the main thread"
    );
    let (tx, requests) = mpsc::channel();
    {
        let mut main = MAIN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(main.is_none(), "double_bt_macos::run is already active");
        *main = Some(tx);
    }

    let result = thread::scope(|s| {
        let worker = s.spawn(f);
        let mut server = Server::default();
        while !worker.is_finished() {
            CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, PUMP_INTERVAL, true);
            while let Ok(request) = requests.try_recv() {
                server.handle(request);
            }
        }
        server.close_all();
        worker.join()
    });

    *MAIN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    result.unwrap_or_else(|payload| panic::resume_unwind(payload))
}

fn send_to_main(request: Request) -> io::Result<()> {
    let main = MAIN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let sender = main.as_ref().ok_or_else(|| {
        io::Error::other("Bluetooth calls need double_bt_macos::run on the main thread")
    })?;
    sender
        .send(request)
        .map_err(|_| io::ErrorKind::BrokenPipe.into())
}

/// Main-thread state: the open channels and their IOBluetooth objects.
#[derive(Default)]
struct Server {
    next_id: LinkId,
    links: HashMap<LinkId, OpenLink>,
}

struct OpenLink {
    device: Retained<IOBluetoothDevice>,
    channel: Retained<IOBluetoothRFCOMMChannel>,
    /// Kept alive for as long as the channel; IOBluetooth holds it weakly.
    _delegate: Retained<Delegate>,
}

impl Server {
    fn handle(&mut self, request: Request) {
        match request {
            Request::Open {
                address,
                channel,
                events,
                reply,
            } => {
                let result = open_channel(&address, channel, events).map(|link| {
                    self.next_id += 1;
                    self.links.insert(self.next_id, link);
                    self.next_id
                });
                let _ = reply.send(result);
            }
            Request::Write { id, bytes, reply } => {
                let result = match self.links.get(&id) {
                    Some(link) => write_all(&link.channel, &bytes),
                    None => Err(io::ErrorKind::NotConnected.into()),
                };
                let _ = reply.send(result);
            }
            Request::Close { id } => {
                if let Some(link) = self.links.remove(&id) {
                    link.close();
                }
            }
        }
    }

    fn close_all(&mut self) {
        for (_, link) in self.links.drain() {
            link.close();
        }
    }
}

impl OpenLink {
    fn close(self) {
        unsafe {
            self.channel.closeChannel();
            self.device.closeConnection();
        }
    }
}

fn ioreturn(context: &str, code: i32) -> io::Error {
    io::Error::other(format!("{context} failed with IOReturn {code:#x}"))
}

fn open_channel(address: &str, channel_id: u8, events: Sender<Event>) -> io::Result<OpenLink> {
    let device =
        unsafe { IOBluetoothDevice::deviceWithAddressString(Some(&NSString::from_str(address))) }
            .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("bad address {address}"),
            )
        })?;
    let delegate = Delegate::new(events);
    let mut channel = None;
    let status = unsafe {
        device.openRFCOMMChannelSync_withChannelID_delegate(
            Some(&mut channel),
            channel_id,
            Some(
                ProtocolObject::<dyn IOBluetoothRFCOMMChannelDelegate>::from_ref(&*delegate)
                    .as_ref(),
            ),
        )
    };
    match channel {
        Some(channel) if status == 0 => Ok(OpenLink {
            device,
            channel,
            _delegate: delegate,
        }),
        channel => {
            // A failed open can leave the baseband connection up, which
            // blocks the next attempt. Tear both down.
            unsafe {
                if let Some(channel) = channel {
                    channel.closeChannel();
                }
                device.closeConnection();
            }
            Err(ioreturn("openRFCOMMChannelSync", status))
        }
    }
}

fn write_all(channel: &IOBluetoothRFCOMMChannel, bytes: &[u8]) -> io::Result<()> {
    let mtu = usize::from(unsafe { channel.getMTU() }).max(1);
    for chunk in bytes.chunks(mtu) {
        let mut chunk = chunk.to_vec();
        let len = u16::try_from(chunk.len()).expect("chunk fits the MTU");
        let status = unsafe { channel.writeSync_length(chunk.as_mut_ptr().cast(), len) };
        if status != 0 {
            return Err(ioreturn("writeSync", status));
        }
    }
    Ok(())
}

/// A paired Bluetooth device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedDevice {
    pub name: String,
    pub address: String,
}

/// Lists devices paired with this Mac. Works from any thread.
#[must_use]
pub fn paired_devices() -> Vec<PairedDevice> {
    let Some(devices) = (unsafe { IOBluetoothDevice::pairedDevices() }) else {
        return Vec::new();
    };
    devices
        .iter()
        .filter_map(|obj| obj.downcast::<IOBluetoothDevice>().ok())
        .filter_map(|device| {
            let address = unsafe { device.addressString() }?.to_string();
            let name =
                unsafe { device.nameOrAddress() }.map_or_else(String::new, |n| n.to_string());
            Some(PairedDevice { name, address })
        })
        .collect()
}

/// An open RFCOMM channel. Only usable inside [`run`]. Dropping it closes the
/// channel and the baseband connection.
pub struct RfcommLink {
    id: LinkId,
    events: Receiver<Event>,
    buf: VecDeque<u8>,
    read_timeout: Option<Duration>,
    closed: bool,
}

impl RfcommLink {
    /// Opens `channel` on the device at `address` (`00:06:66:68:E3:32` or
    /// `00-06-66-68-E3-32`). Blocks until the channel is open, which can take
    /// several seconds while the baseband connection comes up.
    ///
    /// # Errors
    ///
    /// If called outside [`run`], the address is bad, or the channel fails to
    /// open.
    pub fn open(address: &str, channel: u8) -> io::Result<Self> {
        let (event_tx, events) = mpsc::channel();
        let (reply, reply_rx) = mpsc::sync_channel(1);
        send_to_main(Request::Open {
            address: address.to_owned(),
            channel,
            events: event_tx,
            reply,
        })?;
        let id = reply_rx
            .recv()
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))??;
        Ok(Self {
            id,
            events,
            buf: VecDeque::new(),
            read_timeout: None,
            closed: false,
        })
    }

    /// With a timeout, reads that find no data return
    /// [`io::ErrorKind::TimedOut`] instead of blocking.
    pub fn set_read_timeout(&mut self, timeout: Option<Duration>) {
        self.read_timeout = timeout;
    }

    fn handle_event(&mut self, event: Event) {
        match event {
            Event::Data(bytes) => self.buf.extend(bytes),
            Event::Closed => self.closed = true,
        }
    }
}

impl Read for RfcommLink {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while let Ok(event) = self.events.try_recv() {
            self.handle_event(event);
        }
        if self.buf.is_empty() && !self.closed {
            let event = match self.read_timeout {
                Some(t) => self.events.recv_timeout(t),
                None => self
                    .events
                    .recv()
                    .map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(event) => self.handle_event(event),
                Err(RecvTimeoutError::Timeout) => return Err(io::ErrorKind::TimedOut.into()),
                Err(RecvTimeoutError::Disconnected) => self.closed = true,
            }
        }
        let n = out.len().min(self.buf.len());
        for (dst, src) in out.iter_mut().zip(self.buf.drain(..n)) {
            *dst = src;
        }
        Ok(n)
    }
}

impl Write for RfcommLink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let (reply, reply_rx) = mpsc::sync_channel(1);
        send_to_main(Request::Write {
            id: self.id,
            bytes: data.to_vec(),
            reply,
        })?;
        reply_rx
            .recv()
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))??;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for RfcommLink {
    fn drop(&mut self) {
        let _ = send_to_main(Request::Close { id: self.id });
    }
}
