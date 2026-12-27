use std::io;
use std::ptr::null;
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_HANDLE,
    SC_MANAGER_CONNECT, SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS, SERVICE_START, SERVICE_START_PENDING,
    SERVICE_STATUS, SERVICE_STOP, SERVICE_STOP_PENDING, SERVICE_STOPPED, StartServiceW,
};

use super::{ok, wide};

const PATIENCE: Duration = Duration::from_secs(30);

struct Service(SC_HANDLE);

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: the handle was checked when it was taken and is closed only here
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn open(name: &str) -> io::Result<Service> {
    let checked = |h: SC_HANDLE| if h.is_null() { Err(io::Error::last_os_error()) } else { Ok(Service(h)) };
    // SAFETY: null means "this PC" and "the active database"
    let manager = checked(unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) })?;
    let name = wide(name);
    // SAFETY: the manager is open, the name ends with a zero
    checked(unsafe { OpenServiceW(manager.0, name.as_ptr(), SERVICE_QUERY_STATUS | SERVICE_START | SERVICE_STOP) })
}

/// Its state once it is settled: a service that is just starting or stopping takes no orders.
fn settled(service: &Service, name: &str) -> io::Result<u32> {
    let start = Instant::now();
    loop {
        // SAFETY: a structure of numbers, all zeros are valid
        let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
        // SAFETY: the service is open, the structure lives through the call
        ok(unsafe { QueryServiceStatus(service.0, &mut status) })?;
        if !matches!(status.dwCurrentState, SERVICE_START_PENDING | SERVICE_STOP_PENDING) {
            return Ok(status.dwCurrentState);
        }
        if start.elapsed() > PATIENCE {
            return Err(io::Error::new(io::ErrorKind::TimedOut, format!("{name} neither starts nor stops")));
        }
        sleep(Duration::from_millis(100));
    }
}

pub fn stop(name: &str) -> io::Result<bool> {
    let service = open(name)?;
    if settled(&service, name)? == SERVICE_STOPPED {
        return Ok(false);
    }
    // SAFETY: a structure of numbers, all zeros are valid
    let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: the service is open, the structure lives through the call
    ok(unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) })?;
    if settled(&service, name)? == SERVICE_STOPPED {
        Ok(true)
    } else {
        Err(io::Error::other(format!("{name} did not stop")))
    }
}

pub fn start(name: &str) -> io::Result<()> {
    let service = open(name)?;
    if settled(&service, name)? != SERVICE_STOPPED {
        return Ok(());
    }
    // SAFETY: the service is open, no arguments are passed
    ok(unsafe { StartServiceW(service.0, 0, null()) })?;
    settled(&service, name).map(|_| ())
}
