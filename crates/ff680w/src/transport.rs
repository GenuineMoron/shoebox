use std::io;
use std::thread::sleep;
use std::time::{Duration, Instant};

use nusb::transfer::{Bulk, In, Out, TransferError};
use nusb::{Endpoint, ErrorKind, MaybeFuture};

use crate::{Error, Result};

const VENDOR: u16 = 0x04b8;
const PRODUCT: u16 = 0x016b;
const PACKET: usize = 1024;
const PATIENCE: Duration = Duration::from_secs(30);
/// The scanner ignores a command that arrives right behind its last reply, and then waits forever.
const QUIET_AFTER_REPLY: Duration = Duration::from_millis(2);

/// Carries bytes to and from a scanner.
pub trait Transport {
    fn send(&mut self, data: &[u8]) -> Result<()>;
    fn receive(&mut self, size: usize) -> Result<Vec<u8>>;
    /// How long to wait for an answer before giving up.
    fn wait_up_to(&mut self, _: Duration) {}
}

pub struct Usb {
    out: Endpoint<Bulk, Out>,
    input: Endpoint<Bulk, In>,
    last_reply: Instant,
    patience: Duration,
}

impl Usb {
    pub fn open() -> Result<Self> {
        let device = nusb::list_devices()
            .wait()
            .map_err(open_error)?
            .find(|device| device.vendor_id() == VENDOR && device.product_id() == PRODUCT)
            .ok_or(Error::NotFound)?
            .open()
            .wait()
            .map_err(open_error)?;
        let interface = device.claim_interface(0).wait().map_err(open_error)?;
        Ok(Self {
            out: interface.endpoint(0x01).map_err(open_error)?,
            input: interface.endpoint(0x82).map_err(open_error)?,
            last_reply: Instant::now(),
            patience: PATIENCE,
        })
    }
}

fn open_error(error: nusb::Error) -> Error {
    match error.kind() {
        ErrorKind::PermissionDenied => Error::NoAccess,
        ErrorKind::Busy => Error::Busy,
        ErrorKind::Disconnected | ErrorKind::NotFound => Error::NotFound,
        _ => match io::Error::from(error).kind() {
            io::ErrorKind::PermissionDenied => Error::NoAccess,
            _ => Error::NotResponding,
        },
    }
}

impl Transport for Usb {
    /// A scanner that is waking up may take a command in pieces, so finish what was started.
    fn send(&mut self, mut data: &[u8]) -> Result<()> {
        sleep(QUIET_AFTER_REPLY.saturating_sub(self.last_reply.elapsed()));
        let give_up = Instant::now() + self.patience;
        while !data.is_empty() {
            let done = self.out.transfer_blocking(data.to_vec().into(), self.patience.min(Duration::from_secs(5)));
            data = &data[done.actual_len.min(data.len())..];
            match done.status {
                Ok(()) => {}
                Err(TransferError::Cancelled) if Instant::now() < give_up => {}
                Err(status) => {
                    log::warn!("the scanner wouldn't take {:?}: {status}", data.escape_ascii().to_string());
                    return Err(Error::NotResponding);
                }
            }
        }
        Ok(())
    }

    fn receive(&mut self, size: usize) -> Result<Vec<u8>> {
        let mut received = Vec::with_capacity(size);
        while received.len() < size {
            let buffer = self.input.allocate((size - received.len()).next_multiple_of(PACKET));
            let done = self.input.transfer_blocking(buffer, self.patience);
            self.last_reply = Instant::now();
            received.extend_from_slice(&done.buffer[..done.actual_len]);
            done.status.map_err(|status| {
                log::warn!("heard {} of {size} bytes from the scanner, then nothing: {status}", received.len());
                Error::NotResponding
            })?;
        }
        Ok(received)
    }

    fn wait_up_to(&mut self, patience: Duration) {
        self.patience = patience;
    }
}
