//! Password check through PAM, the way every Linux lock screen does it.
//!
//! libpam is loaded when needed (it is on every distribution), so building
//! advina needs no PAM headers. The service is `advina-lock`
//! (/etc/pam.d/advina-lock, installed with advina), or `login` if missing.

use libc::{c_char, c_int, c_void};
use libloading::{Library, Symbol};
use std::ffi::{CStr, CString};

const PAM_SUCCESS: c_int = 0;
const PAM_BUF_ERR: c_int = 5;
const PAM_CONV_ERR: c_int = 19;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_REFRESH_CRED: c_int = 0x0010;

#[repr(C)]
struct Message {
    style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct Response {
    resp: *mut c_char,
    retcode: c_int,
}

type ConvFn = extern "C" fn(c_int, *mut *const Message, *mut *mut Response, *mut c_void) -> c_int;

#[repr(C)]
struct Conv {
    conv: ConvFn,
    data: *mut c_void,
}

struct Answers {
    user: CString,
    password: CString,
}

/// PAM asks its questions here: the user name when echoed, the password otherwise.
extern "C" fn converse(n: c_int, msgs: *mut *const Message, out: *mut *mut Response, data: *mut c_void) -> c_int {
    if n <= 0 || msgs.is_null() || out.is_null() || data.is_null() {
        return PAM_CONV_ERR;
    }
    // SAFETY: PAM passes `n` valid messages and our own `Answers` as data;
    // the replies are malloc'd because PAM frees them.
    unsafe {
        let answers = &*(data as *const Answers);
        let replies = libc::calloc(n as usize, std::mem::size_of::<Response>()) as *mut Response;
        if replies.is_null() {
            return PAM_BUF_ERR;
        }
        for i in 0..n as usize {
            // Linux-PAM passes an array of pointers.
            let m = &**msgs.add(i);
            let answer = match m.style {
                PAM_PROMPT_ECHO_OFF => Some(&answers.password),
                PAM_PROMPT_ECHO_ON => Some(&answers.user),
                _ => None, // information and error texts need no answer
            };
            if let Some(a) = answer {
                (*replies.add(i)).resp = libc::strdup(a.as_ptr());
            }
        }
        *out = replies;
    }
    PAM_SUCCESS
}

fn service() -> &'static str {
    if std::path::Path::new("/etc/pam.d/advina-lock").exists() || std::path::Path::new("/usr/lib/pam.d/advina-lock").exists() {
        "advina-lock"
    } else {
        "login"
    }
}

/// True when `password` is the password of `user`.
pub fn check(user: &str, password: &str) -> Result<bool, String> {
    let lib = unsafe { Library::new("libpam.so.0") }.map_err(|e| format!("PAM is missing: {e}"))?;
    let answers = Box::new(Answers {
        user: CString::new(user).map_err(|_| "bad user name")?,
        password: CString::new(password).map_err(|_| "bad password")?,
    });
    let service = CString::new(service()).unwrap();
    // SAFETY: the symbols have the signatures of <security/pam_appl.h>, and
    // `answers` and `conv` outlive the PAM handle.
    unsafe {
        let start: Symbol<extern "C" fn(*const c_char, *const c_char, *const Conv, *mut *mut c_void) -> c_int> =
            lib.get(b"pam_start\0").map_err(|e| e.to_string())?;
        let authenticate: Symbol<extern "C" fn(*mut c_void, c_int) -> c_int> = lib.get(b"pam_authenticate\0").map_err(|e| e.to_string())?;
        let acct: Symbol<extern "C" fn(*mut c_void, c_int) -> c_int> = lib.get(b"pam_acct_mgmt\0").map_err(|e| e.to_string())?;
        let setcred: Symbol<extern "C" fn(*mut c_void, c_int) -> c_int> = lib.get(b"pam_setcred\0").map_err(|e| e.to_string())?;
        let end: Symbol<extern "C" fn(*mut c_void, c_int) -> c_int> = lib.get(b"pam_end\0").map_err(|e| e.to_string())?;
        let strerror: Symbol<extern "C" fn(*mut c_void, c_int) -> *const c_char> = lib.get(b"pam_strerror\0").map_err(|e| e.to_string())?;

        let conv = Conv { conv: converse, data: &*answers as *const Answers as *mut c_void };
        let mut handle: *mut c_void = std::ptr::null_mut();
        let rc = start(service.as_ptr(), answers.user.as_ptr(), &conv, &mut handle);
        if rc != PAM_SUCCESS || handle.is_null() {
            return Err(format!("PAM could not start ({rc})"));
        }
        let mut rc = authenticate(handle, 0);
        if rc == PAM_SUCCESS {
            rc = acct(handle, 0);
        }
        if rc == PAM_SUCCESS {
            // Renew Kerberos tickets and the like; failing here is harmless.
            setcred(handle, PAM_REFRESH_CRED);
        }
        let ok = rc == PAM_SUCCESS;
        if !ok {
            let why = strerror(handle, rc);
            if !why.is_null() {
                log_failure(CStr::from_ptr(why));
            }
        }
        end(handle, rc);
        Ok(ok)
    }
}

fn log_failure(why: &CStr) {
    eprintln!("advina lock: {}", why.to_string_lossy());
}
