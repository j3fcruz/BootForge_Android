//! JNI entry points for `com.patronhubdevs.bootforge.NativeBridge`.
//!
//! Boundary contract (see ANDROID-USB.md):
//! * All structured data crosses as JSON strings.
//! * Data transfers cross as whole BOT data stages (up to the configured
//!   `max_transfer_bytes`, 256 KiB by default on Android), never per sector.
//! * `UsbTransport.bulkOut/bulkIn` must complete the full transfer (looping in
//!   platform-sized chunks) and return the byte count, or a negative code:
//!   -1 timeout, -2 stall, -3 disconnected, -4 other.
//! * `nativeCancel()` requests cancellation of the active write; it takes
//!   effect at the next chunk boundary. A request made *before* the write has
//!   registered its token is remembered (`CANCEL_REQUESTED`) and applied the
//!   moment the token exists, so it cannot be lost. `nativeClearCancel()` resets
//!   the flag; the app calls it once, before the operation becomes cancellable.
//! * File descriptors passed in are owned by native code from the moment the
//!   call starts and are closed on every return path (including early errors).

use crate::ops;
use bootforge_core::CancelToken;
use bootforge_usb_protocol::{BulkTransport, TransportError};
use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jint, jstring};
use jni::JNIEnv;
use serde_json::json;
use std::fs::File;
use std::os::unix::io::{FromRawFd, OwnedFd};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static CANCEL: Mutex<Option<CancelToken>> = Mutex::new(None);
static CANCEL_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Takes ownership of a descriptor the Kotlin side detached. `None` for negatives.
///
/// # Safety
/// `fd` must be an open descriptor that no other owner will close.
unsafe fn own_fd(fd: jint) -> Option<File> {
    if fd < 0 {
        None
    } else {
        Some(File::from(OwnedFd::from_raw_fd(fd)))
    }
}

struct JniTransport<'a, 'l> {
    env: JNIEnv<'l>,
    obj: &'a JObject<'l>,
    scratch: Option<GlobalRef>,
    scratch_len: usize,
}

fn code_to_error(code: i32) -> TransportError {
    match code {
        -1 => TransportError::Timeout,
        -2 => TransportError::Stall,
        -3 => TransportError::Disconnected,
        c => TransportError::Other(format!("USB transfer failed (code {c})")),
    }
}

impl<'a, 'l> JniTransport<'a, 'l> {
    fn new(env: JNIEnv<'l>, obj: &'a JObject<'l>) -> Self {
        Self {
            env,
            obj,
            scratch: None,
            scratch_len: 0,
        }
    }

    /// Reusable Java byte[] of at least `len` bytes (one allocation, grown on demand).
    fn scratch(&mut self, len: usize) -> Result<JByteArray<'static>, TransportError> {
        if self.scratch.is_none() || self.scratch_len < len {
            let want = len.max(64);
            let a = self
                .env
                .new_byte_array(want as jint)
                .map_err(|e| TransportError::Other(e.to_string()))?;
            let g = self
                .env
                .new_global_ref(&a)
                .map_err(|e| TransportError::Other(e.to_string()))?;
            let _ = self.env.delete_local_ref(a);
            self.scratch = Some(g);
            self.scratch_len = want;
        }
        // SAFETY: the raw handle is kept alive by `self.scratch` (a global
        // reference) for as long as this transport exists; the wrapper has no
        // Drop and is used only within the calling method.
        Ok(unsafe { JByteArray::from_raw(self.scratch.as_ref().unwrap().as_obj().as_raw()) })
    }

    fn invoke(
        &mut self,
        name: &str,
        sig: &str,
        args: &[JValue],
    ) -> Result<jni::objects::JValueOwned<'l>, TransportError> {
        match self.env.call_method(self.obj, name, sig, args) {
            Ok(v) => Ok(v),
            Err(e) => {
                if self.env.exception_check().unwrap_or(false) {
                    let _ = self.env.exception_clear();
                }
                Err(TransportError::Other(format!("{name} failed: {e}")))
            }
        }
    }

    fn invoke_int(
        &mut self,
        name: &str,
        sig: &str,
        args: &[JValue],
    ) -> Result<i32, TransportError> {
        self.invoke(name, sig, args)?
            .i()
            .map_err(|e| TransportError::Other(e.to_string()))
    }

    fn invoke_bool(
        &mut self,
        name: &str,
        sig: &str,
        args: &[JValue],
    ) -> Result<bool, TransportError> {
        self.invoke(name, sig, args)?
            .z()
            .map_err(|e| TransportError::Other(e.to_string()))
    }
}

impl BulkTransport for JniTransport<'_, '_> {
    fn bulk_out(&mut self, data: &[u8], timeout_ms: u32) -> Result<usize, TransportError> {
        let arr = self.scratch(data.len())?;
        // SAFETY: i8 and u8 have identical size/alignment; the slice is only read.
        let bytes = unsafe { std::slice::from_raw_parts(data.as_ptr() as *const i8, data.len()) };
        self.env
            .set_byte_array_region(&arr, 0, bytes)
            .map_err(|e| TransportError::Other(e.to_string()))?;
        let n = self.invoke_int(
            "bulkOut",
            "([BII)I",
            &[
                JValue::from(&arr),
                JValue::Int(data.len() as jint),
                JValue::Int(timeout_ms as jint),
            ],
        )?;
        if n < 0 {
            Err(code_to_error(n))
        } else {
            Ok(n as usize)
        }
    }

    fn bulk_in(&mut self, buf: &mut [u8], timeout_ms: u32) -> Result<usize, TransportError> {
        let arr = self.scratch(buf.len())?;
        let n = self.invoke_int(
            "bulkIn",
            "([BII)I",
            &[
                JValue::from(&arr),
                JValue::Int(buf.len() as jint),
                JValue::Int(timeout_ms as jint),
            ],
        )?;
        if n < 0 {
            return Err(code_to_error(n));
        }
        let n = n as usize;
        if n > buf.len() {
            return Err(TransportError::Other(format!(
                "transport returned {n} bytes for a {} byte buffer",
                buf.len()
            )));
        }
        // SAFETY: as above; the JVM overwrites exactly `n` bytes of the slice.
        let dst = unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut i8, n) };
        self.env
            .get_byte_array_region(&arr, 0, dst)
            .map_err(|e| TransportError::Other(e.to_string()))?;
        Ok(n)
    }

    fn clear_halt(&mut self, endpoint_in: bool) -> Result<(), TransportError> {
        if self.invoke_bool("clearHalt", "(Z)Z", &[JValue::Bool(endpoint_in as u8)])? {
            Ok(())
        } else {
            Err(TransportError::Other("clearHalt failed".into()))
        }
    }

    fn bot_reset(&mut self) -> Result<(), TransportError> {
        if self.invoke_bool("botReset", "()Z", &[])? {
            Ok(())
        } else {
            Err(TransportError::Other("botReset failed".into()))
        }
    }

    fn get_max_lun(&mut self) -> Result<u8, TransportError> {
        let n = self.invoke_int("getMaxLun", "()I", &[])?;
        if n < 0 {
            Err(TransportError::Other("GET MAX LUN not supported".into()))
        } else {
            Ok(n as u8)
        }
    }
}

/// Second handle to the current thread's JNIEnv, used so the progress callback
/// and the transport can both call into Java while `ops::write` runs.
fn dup_env<'a>(env: &JNIEnv<'_>) -> JNIEnv<'a> {
    // SAFETY: JNIEnv is a thin wrapper over the per-thread JNI function table
    // pointer. Both copies are used only on this thread, strictly inside the
    // current native call, and never concurrently (callbacks are synchronous
    // from within `ops::write`).
    unsafe { JNIEnv::from_raw(env.get_raw()).expect("valid JNIEnv") }
}

fn jstr(env: &mut JNIEnv, s: &JString) -> Result<String, String> {
    env.get_string(s)
        .map(String::from)
        .map_err(|e| e.to_string())
}

fn ret(env: &mut JNIEnv, s: String) -> jstring {
    env.new_string(s)
        .map(|j| j.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn guard(f: impl FnOnce() -> String) -> String {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        json!({"ok": false, "error": {"class": "Internal", "message": "native panic"}}).to_string()
    })
}

fn invalid(msg: impl Into<String>) -> String {
    json!({"ok": false, "error": {"class": "Invalid", "message": msg.into()}}).to_string()
}

#[no_mangle]
pub extern "system" fn Java_com_patronhubdevs_bootforge_NativeBridge_nativeVersion<'l>(
    mut env: JNIEnv<'l>,
    _c: JClass<'l>,
) -> jstring {
    ret(&mut env, crate::VERSION.to_string())
}

/// Takes ownership of `fd` (a detached ParcelFileDescriptor); closed on return.
#[no_mangle]
pub extern "system" fn Java_com_patronhubdevs_bootforge_NativeBridge_nativeInspectImage<'l>(
    mut env: JNIEnv<'l>,
    _c: JClass<'l>,
    fd: jint,
) -> jstring {
    let out = guard(|| {
        // SAFETY: the Kotlin caller detached this descriptor, so nothing else
        // owns or closes it; the File takes sole ownership and closes it on drop.
        match unsafe { own_fd(fd) } {
            Some(mut f) => ops::inspect(&mut f),
            None => invalid("invalid file descriptor"),
        }
    });
    ret(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_patronhubdevs_bootforge_NativeBridge_nativeProbeDevice<'l>(
    mut env: JNIEnv<'l>,
    _c: JClass<'l>,
    transport: JObject<'l>,
    info_json: JString<'l>,
) -> jstring {
    let info_s = match jstr(&mut env, &info_json) {
        Ok(s) => s,
        Err(e) => return ret(&mut env, invalid(e)),
    };
    let tenv = dup_env(&env);
    let out = guard(|| match ops::parse_usb_info(&info_s) {
        Ok(info) => ops::probe(JniTransport::new(tenv, &transport), info),
        Err(e) => invalid(e),
    });
    ret(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_patronhubdevs_bootforge_NativeBridge_nativeWriteImage<'l>(
    mut env: JNIEnv<'l>,
    _c: JClass<'l>,
    transport: JObject<'l>,
    info_json: JString<'l>,
    image_fd: jint,
    request_json: JString<'l>,
    listener: JObject<'l>,
) -> jstring {
    // Take ownership FIRST so every early return below closes the descriptor.
    // SAFETY: descriptor was detached by the caller; File owns it from here.
    let Some(mut image) = (unsafe { own_fd(image_fd) }) else {
        return ret(&mut env, invalid("invalid image descriptor"));
    };
    let (info_s, req_s) = match (jstr(&mut env, &info_json), jstr(&mut env, &request_json)) {
        (Ok(a), Ok(b)) => (a, b),
        _ => return ret(&mut env, invalid("bad string arguments")),
    };
    let cancel = CancelToken::new();
    *CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
    // A cancel requested before the token existed must not be lost.
    if CANCEL_REQUESTED.load(Ordering::SeqCst) {
        cancel.cancel();
    }

    let tenv = dup_env(&env);
    let mut penv = dup_env(&env);
    let out = guard(|| {
        let info = match ops::parse_usb_info(&info_s) {
            Ok(i) => i,
            Err(e) => return invalid(e),
        };
        // Progress is throttled so the JNI boundary is crossed ~10x/second at most.
        let mut last = Instant::now() - Duration::from_secs(1);
        let mut last_phase = -1;
        let mut progress = |p: bootforge_core::Progress| {
            let code = ops::phase_code(p.phase);
            if code == last_phase
                && last.elapsed() < Duration::from_millis(100)
                && p.done_bytes != p.total_bytes
            {
                return;
            }
            last = Instant::now();
            last_phase = code;
            if listener.as_raw().is_null() {
                return;
            }
            let r = penv.call_method(
                &listener,
                "onProgress",
                "(IJJ)V",
                &[
                    JValue::Int(code),
                    JValue::Long(p.done_bytes as i64),
                    JValue::Long(p.total_bytes as i64),
                ],
            );
            if r.is_err() {
                let _ = penv.exception_clear();
            }
        };
        ops::write(
            JniTransport::new(tenv, &transport),
            info,
            &mut image,
            &req_s,
            &cancel,
            &mut progress,
        )
    });
    *CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = None;
    ret(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_patronhubdevs_bootforge_NativeBridge_nativeCapacityTest<'l>(
    mut env: JNIEnv<'l>,
    _c: JClass<'l>,
    transport: JObject<'l>,
    info_json: JString<'l>,
    request_json: JString<'l>,
    listener: JObject<'l>,
) -> jstring {
    let (info_s, req_s) = match (jstr(&mut env, &info_json), jstr(&mut env, &request_json)) {
        (Ok(a), Ok(b)) => (a, b),
        _ => return ret(&mut env, invalid("bad string arguments")),
    };
    let cancel = CancelToken::new();
    *CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
    if CANCEL_REQUESTED.load(Ordering::SeqCst) {
        cancel.cancel();
    }
    let tenv = dup_env(&env);
    let mut penv = dup_env(&env);
    let out = guard(|| {
        let info = match ops::parse_usb_info(&info_s) {
            Ok(i) => i,
            Err(e) => return invalid(e),
        };
        let mut last = Instant::now() - Duration::from_secs(1);
        let mut last_phase = -1;
        let mut progress = |p: bootforge_core::Progress| {
            let code = ops::phase_code(p.phase);
            if code == last_phase
                && last.elapsed() < Duration::from_millis(100)
                && p.done_bytes != p.total_bytes
            {
                return;
            }
            last = Instant::now();
            last_phase = code;
            if listener.as_raw().is_null() {
                return;
            }
            let r = penv.call_method(
                &listener,
                "onProgress",
                "(IJJ)V",
                &[
                    JValue::Int(code),
                    JValue::Long(p.done_bytes as i64),
                    JValue::Long(p.total_bytes as i64),
                ],
            );
            if r.is_err() {
                let _ = penv.exception_clear();
            }
        };
        ops::capacity_test(
            JniTransport::new(tenv, &transport),
            info,
            &req_s,
            &cancel,
            &mut progress,
        )
    });
    *CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = None;
    ret(&mut env, out)
}

/// Shared by the read-only calls: registers the cancel token and builds a throttled progress callback.
macro_rules! progress_cb {
    ($penv:ident, $listener:ident) => {{
        let mut last = Instant::now() - Duration::from_secs(1);
        let mut last_phase = -1;
        move |p: bootforge_core::Progress| {
            let code = ops::phase_code(p.phase);
            if code == last_phase
                && last.elapsed() < Duration::from_millis(100)
                && p.done_bytes != p.total_bytes
            {
                return;
            }
            last = Instant::now();
            last_phase = code;
            if $listener.as_raw().is_null() {
                return;
            }
            let r = $penv.call_method(
                &$listener,
                "onProgress",
                "(IJJ)V",
                &[
                    JValue::Int(code),
                    JValue::Long(p.done_bytes as i64),
                    JValue::Long(p.total_bytes as i64),
                ],
            );
            if r.is_err() {
                let _ = $penv.exception_clear();
            }
        }
    }};
}

fn register_cancel() -> CancelToken {
    let cancel = CancelToken::new();
    *CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
    if CANCEL_REQUESTED.load(Ordering::SeqCst) {
        cancel.cancel();
    }
    cancel
}

/// Read-only: partition table, file systems and boot files.
#[no_mangle]
pub extern "system" fn Java_com_patronhubdevs_bootforge_NativeBridge_nativeInspectMedia<'l>(
    mut env: JNIEnv<'l>,
    _c: JClass<'l>,
    transport: JObject<'l>,
    info_json: JString<'l>,
) -> jstring {
    let info_s = match jstr(&mut env, &info_json) {
        Ok(s) => s,
        Err(e) => return ret(&mut env, invalid(e)),
    };
    let cancel = register_cancel();
    let tenv = dup_env(&env);
    let out = guard(|| match ops::parse_usb_info(&info_s) {
        Ok(info) => ops::inspect_media_json(JniTransport::new(tenv, &transport), info, &cancel),
        Err(e) => invalid(e),
    });
    *CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = None;
    ret(&mut env, out)
}

/// Read-only: sequential read speed.
#[no_mangle]
pub extern "system" fn Java_com_patronhubdevs_bootforge_NativeBridge_nativeReadSpeed<'l>(
    mut env: JNIEnv<'l>,
    _c: JClass<'l>,
    transport: JObject<'l>,
    info_json: JString<'l>,
    request_json: JString<'l>,
    listener: JObject<'l>,
) -> jstring {
    let (info_s, req_s) = match (jstr(&mut env, &info_json), jstr(&mut env, &request_json)) {
        (Ok(a), Ok(b)) => (a, b),
        _ => return ret(&mut env, invalid("bad string arguments")),
    };
    let cancel = register_cancel();
    let tenv = dup_env(&env);
    let mut penv = dup_env(&env);
    let out = guard(|| {
        let info = match ops::parse_usb_info(&info_s) {
            Ok(i) => i,
            Err(e) => return invalid(e),
        };
        let mut progress = progress_cb!(penv, listener);
        ops::read_speed_json(
            JniTransport::new(tenv, &transport),
            info,
            &req_s,
            &cancel,
            &mut progress,
        )
    });
    *CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = None;
    ret(&mut env, out)
}

/// Read-only: compares the drive with the source image and inspects its structure.
/// Takes ownership of `image_fd` (closed on every path).
#[no_mangle]
pub extern "system" fn Java_com_patronhubdevs_bootforge_NativeBridge_nativeVerifyMedia<'l>(
    mut env: JNIEnv<'l>,
    _c: JClass<'l>,
    transport: JObject<'l>,
    info_json: JString<'l>,
    image_fd: jint,
    request_json: JString<'l>,
    listener: JObject<'l>,
) -> jstring {
    // SAFETY: descriptor was detached by the caller; File owns it from here.
    let Some(mut image) = (unsafe { own_fd(image_fd) }) else {
        return ret(&mut env, invalid("invalid image descriptor"));
    };
    let (info_s, req_s) = match (jstr(&mut env, &info_json), jstr(&mut env, &request_json)) {
        (Ok(a), Ok(b)) => (a, b),
        _ => return ret(&mut env, invalid("bad string arguments")),
    };
    let cancel = register_cancel();
    let tenv = dup_env(&env);
    let mut penv = dup_env(&env);
    let out = guard(|| {
        let info = match ops::parse_usb_info(&info_s) {
            Ok(i) => i,
            Err(e) => return invalid(e),
        };
        let mut progress = progress_cb!(penv, listener);
        ops::verify_media_json(
            JniTransport::new(tenv, &transport),
            info,
            &mut image,
            &req_s,
            &cancel,
            &mut progress,
        )
    });
    *CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = None;
    ret(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_patronhubdevs_bootforge_NativeBridge_nativeCancel<'l>(
    _env: JNIEnv<'l>,
    _c: JClass<'l>,
) {
    // Record the request first, then signal any registered token; the write path
    // registers its token first, then reads the flag, so one of the two always sees it.
    CANCEL_REQUESTED.store(true, Ordering::SeqCst);
    if let Some(c) = CANCEL.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        c.cancel();
    }
}

/// Resets a stale cancel request. Called once per operation, before it becomes cancellable.
#[no_mangle]
pub extern "system" fn Java_com_patronhubdevs_bootforge_NativeBridge_nativeClearCancel<'l>(
    _env: JNIEnv<'l>,
    _c: JClass<'l>,
) {
    CANCEL_REQUESTED.store(false, Ordering::SeqCst);
}
