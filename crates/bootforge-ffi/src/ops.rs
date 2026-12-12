use bootforge_core::{
    BlockDevice, CancelToken, ConnectionType, DeviceError, DeviceIdentity, Phase, Progress,
    SafetyEngine, TargetPolicy,
};
use bootforge_image::CreationMethod;
use bootforge_image::{inspect_image, recommend, ImageReport, Recommendation};
use bootforge_usb_protocol::{BotConfig, BulkTransport, ScsiBlockDevice, UsbInfo};
use bootforge_verify::{verify_against_source, VerifyError};
use bootforge_writer::media::{inspect_media, read_speed, MediaReport};
use bootforge_writer::{
    create_media, create_media_extract, run_capacity_test, verify_extracted_media, CapacityError,
    CapacityErrorKind, CapacityOptions, ConfirmedCapacityTest, ConfirmedWrite, ExtractOptions,
    TestMode, WriteError, WriteErrorKind, WriteOptions, CAPACITY_TEST_NAME, METHOD_CAPACITY_TEST,
    METHOD_EXTRACT, METHOD_RAW,
};
use serde_json::{json, Value};
use std::io::{Read, Seek};

pub fn phase_code(p: Phase) -> i32 {
    match p {
        Phase::Preparing => 0,
        Phase::Writing => 1,
        Phase::Flushing => 2,
        Phase::Verifying => 3,
        Phase::Done => 4,
    }
}

fn conn_name(c: ConnectionType) -> &'static str {
    match c {
        ConnectionType::Usb => "usb",
        ConnectionType::Sata => "sata",
        ConnectionType::Nvme => "nvme",
        ConnectionType::Mmc => "mmc",
        ConnectionType::Virtual => "virtual",
        ConnectionType::Unknown => "unknown",
    }
}

fn err_json(class: &str, message: String) -> Value {
    json!({"ok": false, "error": {"class": class, "message": message}})
}

fn device_err(e: &DeviceError) -> Value {
    err_json(&format!("{:?}", e.class()), e.to_string())
}

pub fn identity_json(id: &DeviceIdentity) -> Value {
    json!({
        "path": id.path,
        "vendor": id.vendor,
        "model": id.model,
        "serial": id.serial,
        "vendor_id": id.vendor_id,
        "product_id": id.product_id,
        "capacity_bytes": id.capacity_bytes,
        "logical_block_size": id.logical_block_size,
        "connection": conn_name(id.connection),
        "removable": id.removable,
    })
}

fn report_json(r: &ImageReport, rec: &Recommendation) -> Value {
    let assessment = bootforge_image::assess(r, rec);
    json!({
        "ok": true,
        "report": {
            "size_bytes": r.size_bytes,
            "container": format!("{:?}", r.container),
            "hybrid": format!("{:?}", r.hybrid),
            "os": format!("{:?}", r.os),
            "arch": r.arch.iter().map(|a| format!("{a:?}")).collect::<Vec<_>>(),
            "volume_id": r.iso.as_ref().map(|i| i.volume_id.clone()),
            "bios_boot": r.iso.as_ref().map(|i| i.bios_boot),
            "efi_boot": r.iso.as_ref().map(|i| i.efi_boot),
            "windows_install_exceeds_fat32": r.windows.as_ref().map(|w| w.install_exceeds_fat32),
            "windows_install_size_uncertain": r.windows.as_ref().map(|w| w.install_size_uncertain),
            "raw_write_viable": r.raw_write_viable,
            "warnings": r.warnings,
        },
        "compatibility": {
            "level": assessment.level.as_str(),
            "explanation": assessment.explanation,
        },
        "recommendation": {
            "profile": rec.profile.map(|p| format!("{p:?}")),
            "method": rec.method.map(|m| format!("{m:?}")),
            "executable": rec.executable,
            "reasons": rec.reasons,
        },
        "classification": classification_json(r, rec),
        "strategy": strategy_json(r, rec),
        "profile_detail": rec.profile.map(profile_json),
    })
}

fn classification_json(r: &ImageReport, rec: &Recommendation) -> Value {
    let c = bootforge_image::classify(r, rec);
    json!({
        "class": c.class.as_str(),
        "confidence": c.confidence.as_str(),
        "family": c.family,
        "environments": bootforge_image::environments(r),
        "evidence": c.evidence,
        "limitations": c.limitations,
        "boot": {
            "el_torito_bios": r.iso.as_ref().map(|i| i.bios_boot),
            "el_torito_uefi": r.iso.as_ref().map(|i| i.efi_boot),
            "efi_loaders": r.arch.iter().map(|a| format!("{a:?}")).collect::<Vec<_>>(),
            "hybrid_table": format!("{:?}", r.hybrid),
            "secure_boot": "NOT_ASSESSED",
        },
        "wim": r.wim.iter().map(|w| json!({
            "path": w.path, "size": w.size, "valid": w.valid, "images": w.image_count,
            "compression": w.compression, "part": w.part_number, "parts": w.total_parts, "boot_index": w.boot_index,
        })).collect::<Vec<_>>(),
        // The five stages are separate; classification only ever claims the first two.
        "stages": { "inspected": true, "classified": true, "prepared": false, "written": false, "verified": false, "boot_tested": false },
    })
}

/// Which writing strategy would run, and which strategies match the image but are not in this build.
/// `fallback` is always "none": BootForge never switches to another strategy on its own.
fn strategy_json(r: &ImageReport, rec: &Recommendation) -> Value {
    let sel = bootforge_image::select_strategy(r, rec);
    let info = |id| bootforge_image::strategy(id);
    json!({
        "selected": sel.selected.map(|i| i.as_str()),
        "selected_name": sel.selected.map(|i| info(i).name),
        "fallback": "none",
        "candidates": sel.candidates.iter().map(|c| {
            let s = info(c.id);
            json!({
                "id": c.id.as_str(),
                "name": s.name,
                "status": s.implementation.as_str(),
                "applies": c.applies,
                "usable": c.usable,
                "why": c.why,
                "blocked_by": s.blocked_by,
                "output_layout": s.output_layout,
                "firmware": s.firmware,
                "known_limitations": s.known_limitations,
            })
        }).collect::<Vec<_>>(),
    })
}

fn profile_json(id: bootforge_image::ProfileId) -> Value {
    let p = bootforge_image::profile::profile(id);
    json!({
        "id": format!("{id:?}"),
        "name": p.name,
        "characteristics": p.characteristics,
        "methods": p.methods.iter().map(|m| format!("{m:?}")).collect::<Vec<_>>(),
        "partition_scheme": p.partition_schemes,
        "filesystem": p.filesystems,
        "bios_boot": p.bios_boot,
        "uefi_boot": p.uefi_boot,
        "secure_boot": p.secure_boot,
        "external_tools": p.external_tools,
        "verification": p.verification,
        "known_limitations": p.known_limitations,
    })
}

/// Inspect an image given any seekable reader (the Android layer passes a
/// detached SAF file descriptor).
pub fn inspect<R: Read + Seek>(r: &mut R) -> String {
    match inspect_image(r) {
        Ok(rep) => report_json(&rep, &recommend(&rep)).to_string(),
        Err(e) => err_json("Io", format!("cannot read image: {e}")).to_string(),
    }
}

pub fn parse_usb_info(info_json: &str) -> Result<UsbInfo, String> {
    let v: Value =
        serde_json::from_str(info_json).map_err(|e| format!("bad device info JSON: {e}"))?;
    Ok(UsbInfo {
        path: v["path"]
            .as_str()
            .ok_or("device info lacks path")?
            .to_string(),
        vendor_id: v["vendor_id"]
            .as_u64()
            .ok_or("device info lacks vendor_id")? as u16,
        product_id: v["product_id"]
            .as_u64()
            .ok_or("device info lacks product_id")? as u16,
        serial: v["serial"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    })
}

fn bot_config(max_transfer: Option<u64>) -> BotConfig {
    let mut c = BotConfig::default();
    if let Some(m) = max_transfer {
        c.max_transfer_bytes = (m as usize).clamp(4096, 8 << 20);
    }
    c
}

/// Open the device, validate its capabilities and return its identity plus
/// the phrase a user must type to authorise erasing it.
pub fn probe<T: BulkTransport>(transport: T, info: UsbInfo) -> String {
    match ScsiBlockDevice::open(transport, info, bot_config(None)) {
        Ok(mut dev) => {
            let id = dev.device_identity();
            // Static eligibility (system/internal/no-serial). Image size is checked at write time.
            let mut eligibility = SafetyEngine::validate_target(&id, 0, &TargetPolicy::default())
                .map_err(|e| e.to_string());
            if eligibility.is_ok() && dev.write_protected() == Some(true) {
                eligibility = Err(
                    "the drive reports itself write-protected (check its lock switch)".to_string(),
                );
            }
            // The capacity test is the one operation that accepts a drive without a serial number: counterfeit
            // drives very often report none, and they are exactly what the test is for. Every other safety
            // rule (not a system disk, identity re-checked, typed confirmation) still applies.
            let mut cap_elig = SafetyEngine::validate_target(&id, 0, &capacity_policy())
                .map_err(|e| e.to_string());
            if cap_elig.is_ok() && dev.write_protected() == Some(true) {
                cap_elig = Err(
                    "the drive reports itself write-protected (check its lock switch)".to_string(),
                );
            }
            json!({
                "ok": true,
                "capacity_test_eligible": cap_elig.is_ok(),
                "capacity_test_reason": cap_elig.err(),
                "indicators": indicators(&id),
                "eligible": eligibility.is_ok(),
                "ineligible_reason": eligibility.err(),
                "write_protected": dev.write_protected(),
                "identity": identity_json(&id),
                "fingerprint": id.fingerprint(),
                "confirmation_phrase": SafetyEngine::confirmation_phrase(&id),
                "sync_cache_supported": dev.supports_sync_cache(),
                "log": dev.take_log(),
            })
            .to_string()
        }
        Err(e) => device_err(&e).to_string(),
    }
}

/// Policy for the capacity test only; see `probe`.
fn capacity_policy() -> TargetPolicy {
    TargetPolicy {
        allow_unserialed: true,
        ..TargetPolicy::default()
    }
}

/// Weak, non-destructive hints. They are not proof either way; the capacity test is the measurement.
fn indicators(id: &DeviceIdentity) -> Vec<String> {
    let mut v = Vec::new();
    if !id.has_unique_id() {
        v.push("The drive reports no serial number. Genuine drives usually do; many counterfeit ones do not.".to_string());
    }
    let generic = |s: &str| {
        let t = s.trim().to_ascii_lowercase();
        t.is_empty()
            || matches!(
                t.as_str(),
                "usb" | "generic" | "flash disk" | "mass storage" | "storage device" | "disk"
            )
    };
    if generic(&id.vendor) {
        v.push("The drive reports no vendor name, or a generic one.".to_string());
    }
    if generic(&id.model) {
        v.push("The drive reports no model name, or a generic one.".to_string());
    }
    v
}

fn capacity_err_json(e: &CapacityError, log: Vec<String>) -> Value {
    let (class, recovery) = match &e.kind {
        CapacityErrorKind::Preflight(_) => ("Preflight".to_string(), "Nothing was written."),
        CapacityErrorKind::Cancelled => (
            "Cancelled".to_string(),
            "The drive holds test data and has no partition table. Format it on a computer, or write an image with BootForge.",
        ),
        CapacityErrorKind::Device(d) => (
            format!("Device:{:?}", d.class()),
            "The test could not finish, so it says nothing about the drive's real size. The drive may hold test data and have no partition table. Reconnect it and try again; if the error repeats, try another port or cable.",
        ),
    };
    json!({"ok": false, "error": {
        "class": class, "message": e.to_string(),
        "recovery": if e.target_modified { recovery } else { "Nothing was written." },
        "bytes_written": 0, "target_modified": e.target_modified}, "log": log})
}

/// Run a confirmed capacity test. The request carries the same authorisation as a write:
/// `expected_fingerprint`, `typed_phrase`; plus `mode` ("QUICK" or "FULL"), and optionally `seed`,
/// `buffer_bytes`, `max_transfer_bytes`. The drive is erased.
pub fn capacity_test<T: BulkTransport>(
    transport: T,
    info: UsbInfo,
    request_json: &str,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> String {
    let req: Value = match serde_json::from_str(request_json) {
        Ok(v) => v,
        Err(e) => return err_json("Invalid", format!("bad request JSON: {e}")).to_string(),
    };
    let (Some(fp), Some(phrase), Some(mode)) = (
        req["expected_fingerprint"].as_str(),
        req["typed_phrase"].as_str(),
        req["mode"].as_str(),
    ) else {
        return err_json(
            "Invalid",
            "request needs expected_fingerprint, typed_phrase and mode".into(),
        )
        .to_string();
    };
    let mode = match mode {
        "QUICK" => TestMode::Quick,
        "FULL" => TestMode::Full,
        other => return err_json("Invalid", format!("unknown test mode {other}")).to_string(),
    };
    let mut dev = match ScsiBlockDevice::open(
        transport,
        info,
        bot_config(req["max_transfer_bytes"].as_u64()),
    ) {
        Ok(d) => d,
        Err(e) => return device_err(&e).to_string(),
    };
    let id = dev.device_identity();
    if id.fingerprint() != fp {
        return json!({"ok": false, "error": {"class": "Preflight",
            "message": "target device changed since it was confirmed; confirmation invalidated",
            "recovery": "No data was written. Re-select the device and confirm again.",
            "bytes_written": 0, "target_modified": false}, "log": dev.take_log()})
        .to_string();
    }
    if dev.write_protected() == Some(true) {
        return json!({"ok": false, "error": {"class": "WriteProtected",
            "message": "the drive reports itself write-protected, so nothing was written",
            "recovery": "Switch off the drive's write-protect lock (if it has one), reconnect it and try again.",
            "bytes_written": 0, "target_modified": false}, "log": dev.take_log()})
        .to_string();
    }
    let token = match SafetyEngine::confirm(
        &id,
        CAPACITY_TEST_NAME,
        id.capacity_bytes,
        METHOD_CAPACITY_TEST,
        phrase,
    ) {
        Ok(t) => t,
        Err(e) => return preflight_refusal(&e.to_string()),
    };
    let seed = req["seed"].as_u64().unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x5EED)
    });
    let mut opts = CapacityOptions::new(mode, seed);
    if let Some(b) = req["buffer_bytes"].as_u64() {
        opts.buffer_bytes = b as usize;
    }
    let creq = ConfirmedCapacityTest {
        token: &token,
        policy: capacity_policy(),
    };
    match run_capacity_test(&creq, &mut dev, &opts, cancel, progress) {
        Ok(r) => json!({
            "ok": true,
            "kind": "CAPACITY_TEST",
            "mode": r.mode.as_str(),
            "verdict": r.verdict.as_str(),
            "failure": r.failure.map(|f| f.as_str()),
            "reported_bytes": r.reported_bytes,
            "block_size": r.block_size,
            "bytes_tested": r.bytes_tested,
            "first_bad_lba": r.first_bad_lba,
            "real_bytes": r.real_bytes,
            "real_bytes_min": r.real_bytes_range.map(|x| x.0),
            "real_bytes_max": r.real_bytes_range.map(|x| x.1),
            "write_mib_per_s": r.write_mib_per_s,
            "read_mib_per_s": r.read_mib_per_s,
            "seconds": r.write_seconds + r.read_seconds,
            "indicators": indicators(&id),
            "log": dev.take_log(),
        })
        .to_string(),
        Err(e) => capacity_err_json(&e, dev.take_log()).to_string(),
    }
}

fn write_err_json(e: &WriteError, log: Vec<String>) -> Value {
    let class = match &e.kind {
        WriteErrorKind::Preflight(_) => "Preflight".to_string(),
        WriteErrorKind::UnsupportedMethod(_) => "UnsupportedMethod".into(),
        WriteErrorKind::TooLarge { .. } => "TooLarge".into(),
        WriteErrorKind::Device(d) => format!("Device:{:?}", d.class()),
        WriteErrorKind::Source(_) => "Source".into(),
        WriteErrorKind::Cancelled => "Cancelled".into(),
        WriteErrorKind::VerificationFailed(_) => "VerificationFailed".into(),
        WriteErrorKind::VerificationError(_) => "VerificationError".into(),
        WriteErrorKind::Layout(_) => "Layout".into(),
        WriteErrorKind::Filesystem(_) => "Filesystem".into(),
        WriteErrorKind::FilesystemVerification(_) => "VerificationFailed".into(),
    };
    let mut v = json!({
        "ok": false,
        "error": {
            "class": class,
            "message": e.to_string(),
            "recovery": e.recovery_guidance(),
            "bytes_written": e.bytes_written,
            "target_modified": e.target_modified,
        },
        "log": log,
    });
    if let WriteErrorKind::VerificationFailed(r) = &e.kind {
        v["error"]["first_mismatch"] = json!(r.first_mismatch);
    }
    v
}

/// Run a confirmed raw write. `request_json` carries the user's
/// authorisation: `expected_fingerprint` (identity they confirmed),
/// `typed_phrase`, `image_name`, plus optional `buffer_bytes`, `verify`,
/// `max_transfer_bytes`.
fn preflight_refusal(message: &str) -> String {
    json!({"ok": false, "error": {"class": "Preflight", "message": message,
        "recovery": "No data was written.", "bytes_written": 0, "target_modified": false}})
    .to_string()
}

pub fn write<T: BulkTransport, R: Read + Seek>(
    transport: T,
    info: UsbInfo,
    image: &mut R,
    request_json: &str,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> String {
    let req: Value = match serde_json::from_str(request_json) {
        Ok(v) => v,
        Err(e) => return err_json("Invalid", format!("bad request JSON: {e}")).to_string(),
    };
    let (Some(fp), Some(phrase), Some(name)) = (
        req["expected_fingerprint"].as_str(),
        req["typed_phrase"].as_str(),
        req["image_name"].as_str(),
    ) else {
        return err_json(
            "Invalid",
            "request needs expected_fingerprint, typed_phrase and image_name".into(),
        )
        .to_string();
    };
    let (Some(expected_size), Some(method)) =
        (req["expected_image_size"].as_u64(), req["method"].as_str())
    else {
        return err_json(
            "Invalid",
            "request needs expected_image_size and method".into(),
        )
        .to_string();
    };
    let report = match inspect_image(image) {
        Ok(r) => r,
        Err(e) => return err_json("Source", format!("cannot read image: {e}")).to_string(),
    };
    let rec = recommend(&report);
    // The user confirmed one specific image and method; refuse if the file
    // behind the descriptor is not that image or would be written differently.
    // The method is decided by the engine's own recommendation, never by the caller: a request may
    // only confirm exactly the method the engine would use.
    let engine_method = match (rec.method, rec.executable) {
        (Some(CreationMethod::RawWrite), true) => METHOD_RAW,
        (Some(CreationMethod::IsoExtract), true) => METHOD_EXTRACT,
        _ => {
            return preflight_refusal(&format!(
                "this image cannot be written by this build: {}",
                rec.reasons.join("; ")
            ))
        }
    };
    if report.size_bytes != expected_size || method != engine_method {
        return preflight_refusal(
            "the selected image or creation method differs from what was confirmed",
        );
    }

    let mut dev = match ScsiBlockDevice::open(
        transport,
        info,
        bot_config(req["max_transfer_bytes"].as_u64()),
    ) {
        Ok(d) => d,
        Err(e) => return device_err(&e).to_string(),
    };
    let id = dev.device_identity();
    // The confirmation is bound to the identity the user saw; refuse if the
    // device now in front of us is not that device.
    if id.fingerprint() != fp {
        return json!({
            "ok": false,
            "error": {"class": "Preflight", "message": "target device changed since it was confirmed; confirmation invalidated",
                      "recovery": "No data was written. Re-select the device and confirm again.",
                      "bytes_written": 0, "target_modified": false},
            "log": dev.take_log(),
        })
        .to_string();
    }
    if dev.write_protected() == Some(true) {
        return json!({
            "ok": false,
            "error": {"class": "WriteProtected",
                      "message": "the drive reports itself write-protected, so nothing was written",
                      "recovery": "Switch off the drive's write-protect lock (if it has one), reconnect it and try again.",
                      "bytes_written": 0, "target_modified": false},
            "log": dev.take_log(),
        })
        .to_string();
    }
    let token = match SafetyEngine::confirm(&id, name, report.size_bytes, method, phrase) {
        Ok(t) => t,
        Err(e) => {
            return json!({"ok": false, "error": {"class": "Preflight", "message": e.to_string(),
                "recovery": "No data was written.", "bytes_written": 0, "target_modified": false}})
            .to_string()
        }
    };
    let opts = WriteOptions {
        buffer_bytes: req["buffer_bytes"].as_u64().unwrap_or(1 << 20) as usize,
        verify: req["verify"].as_bool().unwrap_or(true),
        clear_stale_gpt_backup: true,
    };
    let creq = ConfirmedWrite {
        image_name: name,
        report: &report,
        recommendation: &rec,
        token: &token,
        policy: TargetPolicy::default(), // never allow unserialed drives from the app
    };
    if engine_method == METHOD_EXTRACT {
        let eopts = ExtractOptions {
            verify: opts.verify,
            buffer_bytes: opts.buffer_bytes,
        };
        return match create_media_extract(&creq, image, &mut dev, &eopts, cancel, progress) {
            Ok(r) => {
                let v = r.verification.as_ref();
                json!({
                    "ok": true,
                    "method": METHOD_EXTRACT,
                    "image_bytes": r.image_bytes,
                    "sha256": Value::Null,
                    "verified": v.is_some(),
                    "verification_performed": v.is_some(),
                    "verified_bytes": v.map(|v| v.bytes),
                    "files": r.files,
                    "directories": r.directories,
                    "files_verified": v.map(|v| v.files),
                    "bytes_copied": r.bytes_copied,
                    "source_filesystem": r.source_filesystem,
                    "volume_label": r.volume_label,
                    "partition_first_lba": r.partition_first_lba,
                    "partition_sectors": r.partition_sectors,
                    "cluster_bytes": r.cluster_bytes,
                    "verification_checks": v.map(|v| v.checks.clone()),
                    "seconds": r.write_seconds,
                    "mib_per_s": r.bytes_copied as f64 / (1 << 20) as f64 / r.write_seconds.max(1e-9),
                    "sync_cache_supported": dev.supports_sync_cache(),
                    "uefi_only": true,
                    "boot_tested": false,
                    "log": dev.take_log(),
                })
                .to_string()
            }
            Err(e) => write_err_json(&e, dev.take_log()).to_string(),
        };
    }
    match create_media(&creq, image, &mut dev, &opts, cancel, progress) {
        Ok(r) => {
            let v = r.verification.as_ref();
            json!({
                "ok": true,
                "method": METHOD_RAW,
                "image_bytes": r.image_bytes,
                "sha256": r.source_sha256,
                "verified": v.map(|v| v.matched).unwrap_or(false),
                "verification_performed": v.is_some(),
                "verified_bytes": v.map(|v| v.bytes_verified),
                "seconds": r.write_seconds,
                "mib_per_s": r.write_mib_per_s,
                "buffer_bytes": r.buffer_bytes,
                "sync_cache_supported": dev.supports_sync_cache(),
                "boot_tested": false,
                "log": dev.take_log(),
            })
            .to_string()
        }
        Err(e) => write_err_json(&e, dev.take_log()).to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Read-only tools. None of these writes to the drive and none needs a typed confirmation.
// ---------------------------------------------------------------------------------------------

fn ro_error(class: &str, message: String, recovery: &str, log: Vec<String>) -> String {
    json!({"ok": false, "error": {"class": class, "message": message, "recovery": recovery,
        "bytes_written": 0, "target_modified": false}, "log": log})
    .to_string()
}

fn ro_device_error(e: &DeviceError, log: Vec<String>) -> String {
    let recovery = match e {
        DeviceError::Disconnected => "The drive was disconnected. Nothing was changed. Reconnect it and run the tool again.",
        DeviceError::Cancelled => "Cancelled. Nothing was changed.",
        _ => "Nothing was changed. Reconnect the drive, try another port or cable, and run the tool again.",
    };
    ro_error(&format!("{:?}", e.class()), e.to_string(), recovery, log)
}

fn media_json(r: &MediaReport) -> Value {
    json!({
        "block_size": r.block_size,
        "capacity_bytes": r.capacity_bytes,
        "table": r.table,
        "gpt_valid": r.gpt_valid,
        "gpt_backup_present": r.gpt_backup_present,
        "disk_signature": r.disk_signature.map(|s| format!("{s:08X}")),
        "whole_drive_filesystem": r.whole_drive_filesystem,
        "partitions": r.partitions.iter().map(|p| json!({
            "index": p.index, "start_lba": p.start_lba, "sectors": p.sectors, "size_bytes": p.size_bytes,
            "type": p.type_label, "name": p.name, "bootable_flag": p.bootable_flag, "is_esp": p.is_esp,
            "filesystem": p.filesystem, "label": p.fs_label,
        })).collect::<Vec<_>>(),
        "boot_files": r.boot_files.iter().map(|f| json!({
            "path": f.path, "size": f.size, "partition": f.partition_index, "role": f.role,
        })).collect::<Vec<_>>(),
        "uefi_architectures": r.uefi_architectures,
        "notes": r.notes,
    })
}

fn open_ro<T: BulkTransport>(
    transport: T,
    info: UsbInfo,
    max_transfer: Option<u64>,
) -> Result<ScsiBlockDevice<T>, String> {
    ScsiBlockDevice::open(transport, info, bot_config(max_transfer))
        .map_err(|e| ro_device_error(&e, vec![]))
}

/// Partition table, partitions, file systems and boot files of the connected drive. Read-only.
pub fn inspect_media_json<T: BulkTransport>(
    transport: T,
    info: UsbInfo,
    cancel: &CancelToken,
) -> String {
    let mut dev = match open_ro(transport, info, None) {
        Ok(d) => d,
        Err(e) => return e,
    };
    let id = dev.device_identity();
    match inspect_media(&mut dev, cancel) {
        Ok(r) => json!({
            "ok": true,
            "kind": "PARTITION_INSPECTION",
            "read_only": true,
            "identity": identity_json(&id),
            "media": media_json(&r),
            "log": dev.take_log(),
        })
        .to_string(),
        Err(e) => ro_device_error(&e, dev.take_log()),
    }
}

/// Sequential read speed from the start of the drive. Read-only.
/// Request: `max_bytes` (default 256 MiB), optional `buffer_bytes`, `max_transfer_bytes`.
pub fn read_speed_json<T: BulkTransport>(
    transport: T,
    info: UsbInfo,
    request_json: &str,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> String {
    let req: Value = match serde_json::from_str(request_json) {
        Ok(v) => v,
        Err(e) => return err_json("Invalid", format!("bad request JSON: {e}")).to_string(),
    };
    let mut dev = match open_ro(transport, info, req["max_transfer_bytes"].as_u64()) {
        Ok(d) => d,
        Err(e) => return e,
    };
    let max = req["max_bytes"].as_u64().unwrap_or(256 << 20);
    let buf = req["buffer_bytes"].as_u64().unwrap_or(1 << 20) as usize;
    match read_speed(&mut dev, max, buf, cancel, progress) {
        Ok(r) => json!({
            "ok": true,
            "kind": "READ_SPEED",
            "read_only": true,
            "bytes_read": r.bytes_read,
            "seconds": r.seconds,
            "mib_per_s": r.mib_per_s,
            "slowest_mib_per_s": r.slowest_mib_per_s,
            "log": dev.take_log(),
        })
        .to_string(),
        Err(e) => ro_device_error(&e, dev.take_log()),
    }
}

/// Boot-media check. Re-reads the drive and compares it with the source image, then inspects the
/// structure. Request: `method` ("RawWrite" or "IsoExtract", must equal what the engine would use for
/// this image), optional `buffer_bytes`, `max_transfer_bytes`.
///
/// `data_verified` says only that the drive's contents equal the image. `boot_verified` is always false:
/// only starting a computer from the drive shows that it boots, and BootForge cannot do that.
pub fn verify_media_json<T: BulkTransport, R: Read + Seek>(
    transport: T,
    info: UsbInfo,
    image: &mut R,
    request_json: &str,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> String {
    let req: Value = match serde_json::from_str(request_json) {
        Ok(v) => v,
        Err(e) => return err_json("Invalid", format!("bad request JSON: {e}")).to_string(),
    };
    let Some(method) = req["method"].as_str() else {
        return err_json("Invalid", "request needs method".into()).to_string();
    };
    let report = match inspect_image(image) {
        Ok(r) => r,
        Err(e) => return err_json("Source", format!("cannot read image: {e}")).to_string(),
    };
    let rec = recommend(&report);
    let engine_method = match (rec.method, rec.executable) {
        (Some(CreationMethod::RawWrite), true) => METHOD_RAW,
        (Some(CreationMethod::IsoExtract), true) => METHOD_EXTRACT,
        _ => {
            return ro_error(
                "Unsupported",
                format!(
                "BootForge would not write this image, so it cannot check a drive against it: {}",
                rec.reasons.join("; ")
            ),
                "Nothing was changed.",
                vec![],
            )
        }
    };
    if method != engine_method {
        return ro_error(
            "Unsupported",
            "the creation method differs from the one BootForge uses for this image".into(),
            "Nothing was changed.",
            vec![],
        );
    }
    let mut dev = match open_ro(transport, info, req["max_transfer_bytes"].as_u64()) {
        Ok(d) => d,
        Err(e) => return e,
    };
    let buf = req["buffer_bytes"].as_u64().unwrap_or(1 << 20) as usize;
    let size = report.size_bytes;
    // (verified, detail JSON) or an early error return
    let (data_verified, detail): (bool, Value) = if engine_method == METHOD_RAW {
        match verify_against_source(image, &mut dev, 0, size, buf, cancel, progress) {
            Ok(r) => (
                r.matched,
                json!({"method": METHOD_RAW, "bytes_compared": r.bytes_verified, "first_mismatch": r.first_mismatch,
                       "image_sha256": r.expected_sha256, "drive_sha256": r.actual_sha256}),
            ),
            Err(VerifyError::Cancelled) => {
                return ro_device_error(&DeviceError::Cancelled, dev.take_log())
            }
            Err(VerifyError::Device(e)) => return ro_device_error(&e, dev.take_log()),
            Err(VerifyError::Source(e)) => {
                return err_json("Source", format!("cannot read image: {e}")).to_string()
            }
        }
    } else {
        match verify_extracted_media(image, size, &mut dev, buf, cancel, progress) {
            Ok(v) => (
                true,
                json!({"method": METHOD_EXTRACT, "files": v.files, "directories": v.directories, "bytes_compared": v.bytes, "checks": v.checks}),
            ),
            Err(WriteErrorKind::Cancelled) => {
                return ro_device_error(&DeviceError::Cancelled, dev.take_log())
            }
            Err(WriteErrorKind::Device(e)) => return ro_device_error(&e, dev.take_log()),
            Err(WriteErrorKind::Source(e)) => {
                return err_json("Source", format!("cannot read image: {e}")).to_string()
            }
            Err(other) => (
                false,
                json!({"method": METHOD_EXTRACT, "reason": WriteError { kind: other, bytes_written: 0, target_modified: false }.to_string()}),
            ),
        }
    };
    let media = match inspect_media(&mut dev, cancel) {
        Ok(m) => media_json(&m),
        Err(e) => return ro_device_error(&e, dev.take_log()),
    };
    json!({
        "ok": true,
        "kind": "BOOT_MEDIA_CHECK",
        "read_only": true,
        "data_verified": data_verified,
        "detail": detail,
        "media": media,
        "boot_verified": false,
        "boot_tested": false,
        "log": dev.take_log(),
    })
    .to_string()
}

#[cfg(test)]
mod tests;
