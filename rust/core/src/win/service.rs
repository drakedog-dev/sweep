use std::io;
use std::ptr::{null, null_mut};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows_sys::Win32::Storage::FileSystem::DELETE;
use windows_sys::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService, DeleteService, OpenSCManagerW,
    OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfig2W, QueryServiceConfigW, QueryServiceStatus, SC_HANDLE,
    SC_MANAGER_CONNECT, SERVICE_AUTO_START, SERVICE_CHANGE_CONFIG, SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
    SERVICE_CONTROL_STOP, SERVICE_DELAYED_AUTO_START_INFO, SERVICE_DEMAND_START, SERVICE_DISABLED, SERVICE_NO_CHANGE,
    SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_START, SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STOP,
    SERVICE_STOP_PENDING, SERVICE_STOPPED, StartServiceW,
};

use super::{ok, wide};
use crate::host::StartType;

const PATIENCE: Duration = Duration::from_secs(30);

struct Service(SC_HANDLE);

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: the handle was checked when it was taken and is closed only here
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn open(name: &str, access: u32) -> io::Result<Service> {
    let checked = |h: SC_HANDLE| if h.is_null() { Err(io::Error::last_os_error()) } else { Ok(Service(h)) };
    // SAFETY: null means "this PC" and "the active database"
    let manager = checked(unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) })?;
    let name = wide(name);
    // SAFETY: the manager is open, the name ends with a zero
    checked(unsafe { OpenServiceW(manager.0, name.as_ptr(), access) })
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
    let service = open(name, SERVICE_QUERY_STATUS | SERVICE_STOP)?;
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
    let service = open(name, SERVICE_QUERY_STATUS | SERVICE_START)?;
    if settled(&service, name)? != SERVICE_STOPPED {
        return Ok(());
    }
    // SAFETY: the service is open, no arguments are passed
    ok(unsafe { StartServiceW(service.0, 0, null()) })?;
    settled(&service, name).map(|_| ())
}

/// `None` when there is no such service.
pub fn start_type(name: &str) -> Option<StartType> {
    let service = open(name, SERVICE_QUERY_CONFIG).ok()?;
    // The structure is followed by the texts it points to; Windows says at most 8 KB. u64 keeps it aligned
    let mut buf = vec![0u64; 1024];
    let mut needed = 0;
    let config = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    // SAFETY: the service is open, the buffer is aligned and as long as stated
    ok(unsafe { QueryServiceConfigW(service.0, config, (buf.len() * 8) as u32, &mut needed) }).ok()?;
    // SAFETY: filled in by the call above
    match unsafe { (*config).dwStartType } {
        SERVICE_DISABLED => Some(StartType::Disabled),
        SERVICE_DEMAND_START => Some(StartType::Manual),
        _ => {
            let mut delayed = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: 0 };
            // SAFETY: the structure is as long as stated and lives through the call
            unsafe {
                QueryServiceConfig2W(
                    service.0,
                    SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
                    (&raw mut delayed).cast(),
                    size_of::<SERVICE_DELAYED_AUTO_START_INFO>() as u32,
                    &mut needed,
                )
            };
            Some(if delayed.fDelayedAutostart != 0 { StartType::Delayed } else { StartType::Automatic })
        }
    }
}

pub fn set_start_type(name: &str, to: StartType) -> io::Result<()> {
    let service = open(name, SERVICE_CHANGE_CONFIG)?;
    let start = match to {
        StartType::Automatic | StartType::Delayed => SERVICE_AUTO_START,
        StartType::Manual => SERVICE_DEMAND_START,
        StartType::Disabled => SERVICE_DISABLED,
    };
    // SAFETY: the service is open; "no change" and null leave everything else as it is
    ok(unsafe {
        ChangeServiceConfigW(
            service.0,
            SERVICE_NO_CHANGE,
            start,
            SERVICE_NO_CHANGE,
            null(),
            null(),
            null_mut(),
            null(),
            null(),
            null(),
            null(),
        )
    })?;
    if start == SERVICE_AUTO_START {
        let delayed = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: i32::from(to == StartType::Delayed) };
        // SAFETY: the service is open, the structure lives through the call
        ok(unsafe {
            ChangeServiceConfig2W(service.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, (&raw const delayed).cast())
        })?;
    }
    Ok(())
}

pub fn delete(name: &str) -> io::Result<()> {
    let service = open(name, DELETE)?;
    // SAFETY: the service is open
    ok(unsafe { DeleteService(service.0) })
}
