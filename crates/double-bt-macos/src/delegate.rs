use std::ffi::c_void;
use std::sync::mpsc::Sender;

use objc2::rc::Retained;
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_io_bluetooth::{IOBluetoothRFCOMMChannel, IOBluetoothRFCOMMChannelDelegate};

pub(crate) enum Event {
    Data(Vec<u8>),
    Closed,
}

pub(crate) struct Ivars {
    events: Sender<Event>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "DoubleRsRfcommDelegate"]
    #[ivars = Ivars]
    pub(crate) struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl IOBluetoothRFCOMMChannelDelegate for Delegate {
        #[unsafe(method(rfcommChannelData:data:length:))]
        fn data(&self, _channel: Option<&IOBluetoothRFCOMMChannel>, ptr: *mut c_void, len: usize) {
            if ptr.is_null() || len == 0 {
                return;
            }
            // SAFETY: IOBluetooth hands us `len` valid bytes for the duration of the call.
            let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) };
            let _ = self.ivars().events.send(Event::Data(bytes.to_vec()));
        }

        #[unsafe(method(rfcommChannelClosed:))]
        fn closed(&self, _channel: Option<&IOBluetoothRFCOMMChannel>) {
            let _ = self.ivars().events.send(Event::Closed);
        }
    }
);

impl Delegate {
    pub(crate) fn new(events: Sender<Event>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars { events });
        unsafe { msg_send![super(this), init] }
    }
}
