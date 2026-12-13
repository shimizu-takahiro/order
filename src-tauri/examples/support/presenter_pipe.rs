//! A child-only stdout pipe for the private-desktop integration driver.

use anyhow::{ensure, Result};
use serde_json::Value;
use std::{
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
    sync::{Arc, Mutex},
};
use windows_sys::Win32::{
    Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT},
    Security::SECURITY_ATTRIBUTES,
    System::{Pipes::CreatePipe, Threading::*},
};

pub type LatestFrame = Arc<Mutex<Option<Value>>>;

struct Attributes(Box<[usize]>);

impl Attributes {
    fn new() -> Result<Self> {
        unsafe {
            let mut size = 0;
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
            ensure!(
                size != 0,
                "size of process attributes: {}",
                io::Error::last_os_error()
            );
            let mut buffer =
                vec![0usize; size.div_ceil(std::mem::size_of::<usize>())].into_boxed_slice();
            ensure!(
                InitializeProcThreadAttributeList(buffer.as_mut_ptr().cast(), 1, 0, &mut size) != 0,
                "initialize process attributes: {}",
                io::Error::last_os_error()
            );
            Ok(Self(buffer))
        }
    }

    fn raw(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.raw());
        }
    }
}

pub struct Redirect {
    // The process attribute retains the handle-list pointer until it is deleted.
    attributes: Attributes,
    _handles: Box<[HANDLE; 2]>,
    reader: File,
    stdout: OwnedHandle,
    null: File,
}

impl Redirect {
    pub fn new() -> Result<Self> {
        let null = OpenOptions::new().read(true).write(true).open("NUL")?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: null_mut(),
            bInheritHandle: 1,
        };
        let mut read = null_mut();
        let mut write = null_mut();
        unsafe {
            ensure!(
                CreatePipe(&mut read, &mut write, &attributes, 0) != 0,
                "create presenter pipe: {}",
                io::Error::last_os_error()
            );
            let reader = File::from_raw_handle(read);
            let stdout = OwnedHandle::from_raw_handle(write);
            ensure!(
                SetHandleInformation(read, HANDLE_FLAG_INHERIT, 0) != 0
                    && SetHandleInformation(
                        null.as_raw_handle(),
                        HANDLE_FLAG_INHERIT,
                        HANDLE_FLAG_INHERIT
                    ) != 0,
                "set presenter handle inheritance: {}",
                io::Error::last_os_error()
            );
            let handles = Box::new([stdout.as_raw_handle(), null.as_raw_handle()]);
            let mut process_attributes = Attributes::new()?;
            ensure!(
                UpdateProcThreadAttribute(
                    process_attributes.raw(),
                    0,
                    PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                    handles.as_ptr().cast(),
                    std::mem::size_of_val(handles.as_ref()),
                    null_mut(),
                    null_mut()
                ) != 0,
                "apply presenter handle list: {}",
                io::Error::last_os_error()
            );
            Ok(Self {
                attributes: process_attributes,
                _handles: handles,
                reader,
                stdout,
                null,
            })
        }
    }

    pub fn startup(&mut self, desktop: *mut u16) -> STARTUPINFOEXW {
        STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: std::mem::size_of::<STARTUPINFOEXW>() as u32,
                lpDesktop: desktop,
                dwFlags: STARTF_USESTDHANDLES,
                hStdInput: self.null.as_raw_handle(),
                hStdOutput: self.stdout.as_raw_handle(),
                hStdError: self.null.as_raw_handle(),
                ..Default::default()
            },
            lpAttributeList: self.attributes.raw(),
        }
    }

    pub fn read_latest(self) -> Result<LatestFrame> {
        let latest = LatestFrame::default();
        let destination = latest.clone();
        let reader = self.reader;
        std::thread::Builder::new()
            .name("Presenter fixture reader".into())
            .spawn(move || {
                for line in BufReader::new(reader).lines() {
                    let Ok(line) = line else { break };
                    match serde_json::from_str(&line) {
                        Ok(frame) => *destination.lock().unwrap() = Some(frame),
                        Err(_) => {
                            *destination.lock().unwrap() =
                                Some(serde_json::json!({"invalidFrame": true}));
                            break;
                        }
                    }
                }
            })?;
        Ok(latest)
    }
}
