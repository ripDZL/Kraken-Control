//! "Check for updates" (Settings): asks GitHub for the newest release when the
//! button is pressed, and only then. Nothing is downloaded or installed; the
//! user gets a button that opens the releases page.

/// Always GitHub's own "latest release" page, never an address from the reply.
pub const PAGE: &str = "https://github.com/ripDZL/Kraken-Control/releases/latest";
const HOST: &str = "api.github.com";
const PATH: &str = "/repos/ripDZL/Kraken-Control/releases/latest";
/// The reply is some 5 KB; anything much larger isn't it.
const MAX_REPLY: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// This version, or a newer one (built from source).
    UpToDate,
    Newer(String),
}

/// Blocking; run it on a thread.
pub fn check() -> Result<Answer, String> {
    let (status, body) = imp::get(HOST, PATH)?;
    match status {
        200 => answer(&body, env!("CARGO_PKG_VERSION")),
        403 | 429 => Err("GitHub allows no more checks from this network right now. Try again in an hour".into()),
        s => Err(format!("GitHub answered with error {s}")),
    }
}

/// "v0.13.1" or "0.13.1".
fn version(s: &str) -> Option<[u32; 3]> {
    let mut parts = s.trim().trim_start_matches('v').split('.').map(|p| p.parse::<u32>().ok());
    let v = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(v)
}

fn answer(body: &[u8], current: &str) -> Result<Answer, String> {
    let latest = serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| version(v.get("tag_name")?.as_str()?))
        .ok_or("GitHub's reply names no version")?;
    let current = version(current).ok_or("this build has no version")?;
    Ok(if latest > current { Answer::Newer(format!("{}.{}.{}", latest[0], latest[1], latest[2])) } else { Answer::UpToDate })
}

#[cfg(any(windows, feature = "check-win"))]
mod imp {
    use std::ffi::c_void;
    use std::io;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE,
    };

    use crate::sys::wide;

    /// A WinHTTP handle, closed when dropped.
    struct Handle(*mut c_void);

    impl Handle {
        fn new(h: *mut c_void) -> Result<Self, String> {
            if h.is_null() {
                Err(last_error())
            } else {
                Ok(Self(h))
            }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: `new` only keeps non-null handles from WinHTTP, and each is closed once.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    fn last_error() -> String {
        match io::Error::last_os_error().raw_os_error() {
            // ERROR_WINHTTP_TIMEOUT, _NAME_NOT_RESOLVED, _CANNOT_CONNECT, _CONNECTION_ERROR
            Some(12002 | 12007 | 12029 | 12030) => "Could not reach GitHub. Check the internet connection".into(),
            code => format!("Could not reach GitHub (error {})", code.unwrap_or(0)),
        }
    }

    /// HTTPS GET with the system's proxy settings and certificate checks: (status, body).
    pub fn get(host: &str, path: &str) -> Result<(u32, Vec<u8>), String> {
        let ok = |r: i32| if r == 0 { Err(last_error()) } else { Ok(()) };
        // GitHub's API refuses requests without a user agent.
        let agent = wide(concat!("kraken-control/", env!("CARGO_PKG_VERSION")));
        let (host, path, verb) = (wide(host), wide(path), wide("GET"));
        // SAFETY: every string is NUL-terminated and outlives the calls, every handle is
        // live, and buffer lengths match their buffers. Synchronous session (flags 0).
        unsafe {
            let session = Handle::new(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
            ok(WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 10000))?;
            let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
            let request = Handle::new(WinHttpOpenRequest(connection.0, verb.as_ptr(), path.as_ptr(), null(), null(), null(), WINHTTP_FLAG_SECURE))?;
            ok(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
            ok(WinHttpReceiveResponse(request.0, null_mut()))?;
            let (mut status, mut len) = (0u32, 4u32);
            let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
            ok(WinHttpQueryHeaders(request.0, what, null(), &mut status as *mut u32 as *mut c_void, &mut len, null_mut()))?;
            let (mut body, mut buf) = (Vec::new(), [0u8; 8192]);
            loop {
                let mut n = 0u32;
                ok(WinHttpReadData(request.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut n))?;
                if n == 0 {
                    return Ok((status, body));
                }
                body.extend_from_slice(&buf[..n as usize]);
                if body.len() > super::MAX_REPLY {
                    return Err("GitHub's reply is too large".into());
                }
            }
        }
    }
}

/// Demo builds: the system's curl.
#[cfg(not(any(windows, feature = "check-win")))]
mod imp {
    pub fn get(host: &str, path: &str) -> Result<(u32, Vec<u8>), String> {
        let out = std::process::Command::new("curl")
            .args(["-s", "-m", "10", "-w", "%{stderr}%{http_code}", "--max-filesize", &super::MAX_REPLY.to_string()])
            .arg(format!("https://{host}{path}"))
            .output()
            .map_err(|e| format!("curl: {e}"))?;
        match String::from_utf8_lossy(&out.stderr).trim().parse() {
            Ok(0) | Err(_) => Err("Could not reach GitHub. Check the internet connection".into()),
            Ok(status) => Ok((status, out.stdout)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        let reply = |tag: &str| format!(r#"{{"tag_name":"{tag}","html_url":"https://example.com/other"}}"#).into_bytes();
        let ask = |tag: &str, now: &str| answer(&reply(tag), now);
        assert_eq!(ask("v0.13.1", "0.13.1"), Ok(Answer::UpToDate));
        assert_eq!(ask("v0.14.0", "0.13.1"), Ok(Answer::Newer("0.14.0".into())));
        assert_eq!(ask("v0.13.10", "0.13.9"), Ok(Answer::Newer("0.13.10".into())), "compared as numbers");
        assert_eq!(ask("v1.0.0", "0.99.99"), Ok(Answer::Newer("1.0.0".into())));
        assert_eq!(ask("v0.13.1", "0.14.0"), Ok(Answer::UpToDate), "built from source, newer than the release");
        for bad in ["", "v1", "v1.2.3.4", "v1.x.3", "nightly"] {
            assert!(ask(bad, "0.13.1").is_err(), "{bad}");
        }
        assert!(answer(b"<html>sign in to the hotel wifi</html>", "0.13.1").is_err());
        assert!(version(env!("CARGO_PKG_VERSION")).is_some());
    }

    /// The real request. Needs the internet, so only CI runs it (`-- --ignored`);
    /// GitHub limits checks per address and CI machines share theirs.
    #[test]
    #[ignore = "needs the internet"]
    fn asks_github() {
        match check() {
            Ok(a) => println!("{a:?}"),
            Err(e) => assert!(e.contains("no more checks"), "{e}"),
        }
    }
}
