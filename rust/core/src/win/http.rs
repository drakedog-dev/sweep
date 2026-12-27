//! Web requests through WinHTTP, which is part of Windows: with its certificates and the proxy of the user.

use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Networking::WinHttp::{
    URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_INTERNET_SCHEME_HTTPS,
    WINHTTP_OPTION_URL, WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_FLAG_NUMBER64,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpQueryOption, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};

use super::{narrow, ok, wide};
use crate::release::{Head, Sink};

struct Net(*mut c_void);

impl Net {
    fn new(raw: *mut c_void) -> io::Result<Self> {
        if raw.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(raw)) }
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        // SAFETY: the handle was checked when it was taken and is closed only here
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub fn get(address: &str, from: u64, sink: Sink) -> io::Result<Head> {
    let url = wide(address);
    // Lengths of "all" ask for pointers into the address itself
    let mut parts = URL_COMPONENTS {
        dwStructSize: size_of::<URL_COMPONENTS>() as u32,
        dwHostNameLength: u32::MAX,
        dwUrlPathLength: u32::MAX,
        dwExtraInfoLength: u32::MAX,
        ..Default::default()
    };
    // SAFETY: the address ends with a zero, the structure has its size filled in
    ok(unsafe { WinHttpCrackUrl(url.as_ptr(), 0, 0, &mut parts) })?;
    // SAFETY: the pointers lead into `url`, which lives until the end; the path runs to its closing zero
    let host = unsafe { std::slice::from_raw_parts(parts.lpszHostName, parts.dwHostNameLength as usize) };
    let host = wide(narrow(host));
    let secure = if parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS { WINHTTP_FLAG_SECURE } else { 0 };

    let agent = wide(format!("Sweep/{}", crate::VERSION));
    // SAFETY: the name ends with a zero, no proxy is given by hand
    let session =
        Net::new(unsafe { WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0) })?;
    // SAFETY: the session is open; the numbers are milliseconds
    ok(unsafe { WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 30_000) })?;
    // SAFETY: the session is open, the name ends with a zero
    let connection = Net::new(unsafe { WinHttpConnect(session.0, host.as_ptr(), parts.nPort, 0) })?;
    let verb = wide("GET");
    // SAFETY: the connection is open, the texts end with zeros, the rest is optional
    let request = Net::new(unsafe {
        WinHttpOpenRequest(connection.0, verb.as_ptr(), parts.lpszUrlPath, null(), null(), null(), secure)
    })?;
    let headers = if from > 0 { wide(format!("Range: bytes={from}-")) } else { vec![0] };
    // SAFETY: the request is open, the headers are as long as stated, nothing is sent with them
    ok(unsafe { WinHttpSendRequest(request.0, headers.as_ptr(), headers.len() as u32 - 1, null(), 0, 0, 0) })?;
    // SAFETY: the request was sent
    ok(unsafe { WinHttpReceiveResponse(request.0, null_mut()) })?;

    let head = Head {
        status: header::<u32>(&request, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER)?,
        address: final_address(&request).unwrap_or_else(|| address.to_string()),
        length: header::<u64>(&request, WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64).ok(),
    };
    let mut buf = vec![0u8; 1 << 16];
    let mut got = 0u64;
    loop {
        let mut n = 0;
        // SAFETY: the buffer is as long as stated
        ok(unsafe { WinHttpReadData(request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) })?;
        if n == 0 {
            break;
        }
        got += u64::from(n);
        sink(&head, &buf[..n as usize])?;
    }
    if head.length.is_some_and(|l| got < l) {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(head)
}

/// A header that is a number; `T` has the size the question asks for.
fn header<T: Default>(request: &Net, question: u32) -> io::Result<T> {
    let (mut out, mut len) = (T::default(), size_of::<T>() as u32);
    // SAFETY: the request has its answer; the number is as long as stated
    ok(unsafe { WinHttpQueryHeaders(request.0, question, null(), (&raw mut out).cast(), &mut len, null_mut()) })?;
    Ok(out)
}

fn final_address(request: &Net) -> Option<String> {
    let mut buf = vec![0u16; 4096];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: the buffer is as long as stated, in bytes
    let done = unsafe { WinHttpQueryOption(request.0, WINHTTP_OPTION_URL, buf.as_mut_ptr().cast(), &mut len) };
    (done != 0).then(|| narrow(&buf))
}
