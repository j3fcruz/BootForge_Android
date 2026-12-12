use super::*;
use bootforge_usb_protocol::mock::{Faults, MockBotTarget};
use serde_json::Value;
use std::io::Cursor;

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// The Safety Engine allows one destructive operation per process, so tests
/// that write must not overlap.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn info() -> UsbInfo {
    UsbInfo {
        path: "usb:1-2".into(),
        vendor_id: 0x1234,
        product_id: 0xABCD,
        serial: Some("SER42".into()),
    }
}

fn disk_image(len: usize) -> Vec<u8> {
    let mut img: Vec<u8> = (0..len).map(|i| (i * 17 % 251) as u8).collect();
    img[..512].fill(0);
    img[446] = 0x80;
    img[446 + 4] = 0x0C;
    img[446 + 8..446 + 12].copy_from_slice(&2048u32.to_le_bytes());
    img[446 + 12..446 + 16].copy_from_slice(&((len / 512 - 2048) as u32).to_le_bytes());
    img[510] = 0x55;
    img[511] = 0xAA;
    img
}

fn parse(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

fn request(fp: &str, phrase: &str, extra: Value) -> String {
    let mut v = json!({"expected_fingerprint": fp, "typed_phrase": phrase, "image_name": "disk.img", "expected_image_size": 4194304u64, "method": "RawWrite"});
    for (k, val) in extra.as_object().unwrap() {
        v[k] = val.clone();
    }
    v.to_string()
}

fn probe_fp(t: MockBotTarget) -> (Value, MockBotTarget) {
    // probe consumes a transport; build a second identical target for the write.
    let v = parse(&probe(t, info()));
    (v, MockBotTarget::new(0, 512))
}

#[test]
fn inspect_json_describes_image() {
    let v = parse(&inspect(&mut Cursor::new(disk_image(4 << 20))));
    assert_eq!(v["ok"], true);
    assert_eq!(v["report"]["container"], "RawDisk");
    assert_eq!(v["recommendation"]["method"], "RawWrite");
    assert_eq!(v["recommendation"]["executable"], true);
    let bad = parse(&inspect(&mut Cursor::new(vec![9u8; 4096])));
    assert_eq!(bad["recommendation"]["executable"], false);
}

#[test]
fn probe_returns_identity_fingerprint_and_phrase() {
    let (v, _) = probe_fp(MockBotTarget::new(8 << 20, 512));
    assert_eq!(v["ok"], true);
    assert_eq!(v["identity"]["vendor"], "ACME");
    assert_eq!(v["identity"]["capacity_bytes"], 8 << 20);
    assert_eq!(v["identity"]["connection"], "usb");
    assert_eq!(v["confirmation_phrase"], "ERASE usb:1-2");
    assert!(v["fingerprint"].as_str().unwrap().contains("1234:abcd"));
}

#[test]
fn probe_error_is_structured() {
    let t = MockBotTarget::new(1 << 16, 512).with_faults(Faults {
        device_type: 5,
        ..Faults::default()
    });
    let v = parse(&probe(t, info()));
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["class"], "Invalid");
}

#[test]
fn confirmed_write_end_to_end() {
    let _g = serial();
    let img = disk_image(4 << 20);
    let (p, _) = probe_fp(MockBotTarget::new(8 << 20, 512));
    let fp = p["fingerprint"].as_str().unwrap().to_string();
    let mut progress = vec![];
    let mut target = MockBotTarget::new(8 << 20, 512);
    // run through a shared handle so the storage can be inspected afterwards
    let out = {
        let t = &mut target;
        struct Ref<'a>(&'a mut MockBotTarget);
        impl BulkTransport for Ref<'_> {
            fn bulk_out(
                &mut self,
                d: &[u8],
                t: u32,
            ) -> Result<usize, bootforge_usb_protocol::TransportError> {
                self.0.bulk_out(d, t)
            }
            fn bulk_in(
                &mut self,
                b: &mut [u8],
                t: u32,
            ) -> Result<usize, bootforge_usb_protocol::TransportError> {
                self.0.bulk_in(b, t)
            }
            fn clear_halt(
                &mut self,
                i: bool,
            ) -> Result<(), bootforge_usb_protocol::TransportError> {
                self.0.clear_halt(i)
            }
            fn bot_reset(&mut self) -> Result<(), bootforge_usb_protocol::TransportError> {
                self.0.bot_reset()
            }
        }
        write(
            Ref(t),
            info(),
            &mut Cursor::new(img.clone()),
            &request(
                &fp,
                "ERASE usb:1-2",
                json!({"buffer_bytes": 65536, "max_transfer_bytes": 16384}),
            ),
            &CancelToken::new(),
            &mut |p| progress.push(p),
        )
    };
    let v = parse(&out);
    assert_eq!(v["ok"], true, "{out}");
    assert_eq!(v["verified"], true);
    assert_eq!(
        v["boot_tested"], false,
        "boot compatibility is never claimed"
    );
    assert_eq!(v["sha256"], bootforge_verify::sha256_bytes(&img));
    assert_eq!(&target.storage[..img.len()], &img[..]);
    assert!(progress.iter().any(|p| p.phase == Phase::Verifying));
}

#[test]
fn swapped_device_or_bad_phrase_writes_nothing() {
    let _g = serial();
    let img = disk_image(4 << 20);
    let (p, _) = probe_fp(MockBotTarget::new(8 << 20, 512));
    let fp = p["fingerprint"].as_str().unwrap().to_string();

    // different capacity => different fingerprint => refused
    let mut other = MockBotTarget::new(16 << 20, 512);
    let out = write_to(&mut other, &img, &request(&fp, "ERASE usb:1-2", json!({})));
    let v = parse(&out);
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["class"], "Preflight");
    assert_eq!(v["error"]["target_modified"], false);
    assert!(other.storage.iter().all(|&b| b == 0));

    // right device, wrong phrase
    let mut same = MockBotTarget::new(8 << 20, 512);
    let out = write_to(&mut same, &img, &request(&fp, "yes please", json!({})));
    assert_eq!(parse(&out)["error"]["class"], "Preflight");
    assert!(same.storage.iter().all(|&b| b == 0));

    // malformed request
    let out = write_to(&mut same, &img, "{not json");
    assert_eq!(parse(&out)["error"]["class"], "Invalid");
    let out = write_to(&mut same, &img, "{}");
    assert_eq!(parse(&out)["error"]["class"], "Invalid");
}

fn write_to(target: &mut MockBotTarget, img: &[u8], req: &str) -> String {
    struct Ref<'a>(&'a mut MockBotTarget);
    impl BulkTransport for Ref<'_> {
        fn bulk_out(
            &mut self,
            d: &[u8],
            t: u32,
        ) -> Result<usize, bootforge_usb_protocol::TransportError> {
            self.0.bulk_out(d, t)
        }
        fn bulk_in(
            &mut self,
            b: &mut [u8],
            t: u32,
        ) -> Result<usize, bootforge_usb_protocol::TransportError> {
            self.0.bulk_in(b, t)
        }
        fn clear_halt(&mut self, i: bool) -> Result<(), bootforge_usb_protocol::TransportError> {
            self.0.clear_halt(i)
        }
        fn bot_reset(&mut self) -> Result<(), bootforge_usb_protocol::TransportError> {
            self.0.bot_reset()
        }
    }
    write(
        Ref(target),
        info(),
        &mut Cursor::new(img.to_vec()),
        req,
        &CancelToken::new(),
        &mut |_| {},
    )
}

#[test]
fn unplug_mid_write_reports_recovery_guidance() {
    let _g = serial();
    let img = disk_image(4 << 20);
    let (p, _) = probe_fp(MockBotTarget::new(8 << 20, 512));
    let fp = p["fingerprint"].as_str().unwrap().to_string();
    let mut t = MockBotTarget::new(8 << 20, 512).with_faults(Faults {
        disconnect_after_commands: Some(15),
        ..Faults::default()
    });
    let out = write_to(
        &mut t,
        &img,
        &request(&fp, "ERASE usb:1-2", json!({"max_transfer_bytes": 8192})),
    );
    let v = parse(&out);
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["class"], "Device:Disconnected");
    assert_eq!(v["error"]["target_modified"], true);
    assert!(v["error"]["recovery"]
        .as_str()
        .unwrap()
        .contains("NOT be considered bootable"));
}

#[test]
fn cancellation_is_reported() {
    let _g = serial();
    let img = disk_image(4 << 20);
    let (p, _) = probe_fp(MockBotTarget::new(8 << 20, 512));
    let fp = p["fingerprint"].as_str().unwrap().to_string();
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let mut t = MockBotTarget::new(8 << 20, 512);
    struct Ref<'a>(&'a mut MockBotTarget);
    impl BulkTransport for Ref<'_> {
        fn bulk_out(
            &mut self,
            d: &[u8],
            t: u32,
        ) -> Result<usize, bootforge_usb_protocol::TransportError> {
            self.0.bulk_out(d, t)
        }
        fn bulk_in(
            &mut self,
            b: &mut [u8],
            t: u32,
        ) -> Result<usize, bootforge_usb_protocol::TransportError> {
            self.0.bulk_in(b, t)
        }
        fn clear_halt(&mut self, i: bool) -> Result<(), bootforge_usb_protocol::TransportError> {
            self.0.clear_halt(i)
        }
        fn bot_reset(&mut self) -> Result<(), bootforge_usb_protocol::TransportError> {
            self.0.bot_reset()
        }
    }
    let out = write(
        Ref(&mut t),
        info(),
        &mut Cursor::new(img),
        &request(&fp, "ERASE usb:1-2", json!({"buffer_bytes": 262144})),
        &cancel,
        &mut |p| {
            if p.phase == Phase::Writing && p.done_bytes >= 524288 {
                c2.cancel();
            }
        },
    );
    let v = parse(&out);
    assert_eq!(v["error"]["class"], "Cancelled");
    assert_eq!(v["error"]["target_modified"], true);
}

#[test]
fn image_size_or_method_differing_from_confirmation_writes_nothing() {
    let _g = serial();
    let img = disk_image(4 << 20);
    let (p, _) = probe_fp(MockBotTarget::new(8 << 20, 512));
    let fp = p["fingerprint"].as_str().unwrap().to_string();

    // The user confirmed a different image size than the file now behind the descriptor.
    let mut t = MockBotTarget::new(8 << 20, 512);
    let req = request(
        &fp,
        "ERASE usb:1-2",
        json!({"expected_image_size": 1234u64}),
    );
    let v = parse(&write_to(&mut t, &img, &req));
    assert_eq!(v["error"]["class"], "Preflight");
    assert!(t.storage.iter().all(|&b| b == 0));

    // A creation method other than the confirmed, supported one.
    let req = request(&fp, "ERASE usb:1-2", json!({"method": "ExtractFat32"}));
    let v = parse(&write_to(&mut t, &img, &req));
    assert_eq!(v["error"]["class"], "Preflight");
    assert!(t.storage.iter().all(|&b| b == 0));

    // Requests that omit the binding fields are invalid, not defaulted.
    let mut raw = parse(&request(&fp, "ERASE usb:1-2", json!({})));
    raw.as_object_mut().unwrap().remove("expected_image_size");
    let v = parse(&write_to(&mut t, &img, &raw.to_string()));
    assert_eq!(v["error"]["class"], "Invalid");
    assert!(t.storage.iter().all(|&b| b == 0));
}

#[test]
fn drive_without_serial_is_reported_ineligible_and_never_written() {
    let _g = serial();
    let mut no_serial = info();
    no_serial.serial = None;
    let v = parse(&probe(MockBotTarget::new(8 << 20, 512), no_serial.clone()));
    assert_eq!(v["ok"], true);
    assert_eq!(v["eligible"], false);
    assert!(v["ineligible_reason"].as_str().unwrap().contains("serial"));

    // Even with a correct fingerprint and phrase the engine refuses to write to it.
    let fp = v["fingerprint"].as_str().unwrap().to_string();
    let phrase = v["confirmation_phrase"].as_str().unwrap().to_string();
    let img = disk_image(4 << 20);
    let mut t = MockBotTarget::new(8 << 20, 512);
    struct Ref<'a>(&'a mut MockBotTarget);
    impl BulkTransport for Ref<'_> {
        fn bulk_out(
            &mut self,
            d: &[u8],
            t: u32,
        ) -> Result<usize, bootforge_usb_protocol::TransportError> {
            self.0.bulk_out(d, t)
        }
        fn bulk_in(
            &mut self,
            b: &mut [u8],
            t: u32,
        ) -> Result<usize, bootforge_usb_protocol::TransportError> {
            self.0.bulk_in(b, t)
        }
        fn clear_halt(&mut self, i: bool) -> Result<(), bootforge_usb_protocol::TransportError> {
            self.0.clear_halt(i)
        }
        fn bot_reset(&mut self) -> Result<(), bootforge_usb_protocol::TransportError> {
            self.0.bot_reset()
        }
    }
    let out = write(
        Ref(&mut t),
        no_serial,
        &mut Cursor::new(img),
        &request(&fp, &phrase, json!({})),
        &CancelToken::new(),
        &mut |_| {},
    );
    let w = parse(&out);
    assert_eq!(w["ok"], false);
    assert_eq!(w["error"]["target_modified"], false);
    assert!(
        t.storage.iter().all(|&b| b == 0),
        "no byte may be written to an unserialed drive"
    );
}

const WINDOWS_STYLE_ISO: &[u8] =
    include_bytes!("../../../bootforge-image/tests/fixtures/udf_joliet.iso");

fn extract_request(fp: &str, size: u64, method: &str, extra: Value) -> String {
    let mut v = json!({"expected_fingerprint": fp, "typed_phrase": "ERASE usb:1-2", "image_name": "win.iso",
        "expected_image_size": size, "method": method});
    for (k, val) in extra.as_object().unwrap() {
        v[k] = val.clone();
    }
    v.to_string()
}

#[test]
fn windows_style_image_is_extracted_to_gpt_fat32_and_reported_with_file_counts() {
    let _g = serial();
    let ins = parse(&inspect(&mut Cursor::new(WINDOWS_STYLE_ISO.to_vec())));
    assert_eq!(ins["ok"], true, "{ins}");
    assert_eq!(ins["recommendation"]["method"], "IsoExtract", "{ins}");
    assert_eq!(ins["recommendation"]["executable"], true, "{ins}");
    let size = ins["report"]["size_bytes"].as_u64().unwrap();

    let mut target0 = MockBotTarget::new(64 << 20, 512);
    let pv = parse(&probe(MockBotTarget::new(64 << 20, 512), info()));
    let fp = pv["fingerprint"].as_str().unwrap().to_string();

    // the caller may not pick another method than the engine's
    let refused = parse(&write_to(
        &mut target0,
        WINDOWS_STYLE_ISO,
        &extract_request(&fp, size, "RawWrite", json!({})),
    ));
    assert_eq!(refused["ok"], false);
    assert_eq!(refused["error"]["class"], "Preflight");
    assert_eq!(refused["error"]["target_modified"], false);
    assert!(target0.storage.iter().all(|&b| b == 0));

    let out = write_to(
        &mut target0,
        WINDOWS_STYLE_ISO,
        &extract_request(
            &fp,
            size,
            "IsoExtract",
            json!({"max_transfer_bytes": 65536}),
        ),
    );
    let v = parse(&out);
    assert_eq!(v["ok"], true, "{out}");
    assert_eq!(v["method"], "IsoExtract");
    assert_eq!(v["verified"], true);
    assert_eq!(v["files"], 306);
    assert_eq!(v["files_verified"], 306);
    assert_eq!(v["source_filesystem"], "UDF");
    assert_eq!(v["uefi_only"], true);
    assert_eq!(v["boot_tested"], false);
    assert_eq!(&target0.storage[512..520], b"EFI PART");
    assert_eq!(target0.storage[510..512], [0x55, 0xAA]);

    // verification disabled: no claim of verification
    let mut t2 = MockBotTarget::new(64 << 20, 512);
    let v2 = parse(&write_to(
        &mut t2,
        WINDOWS_STYLE_ISO,
        &extract_request(
            &fp,
            size,
            "IsoExtract",
            json!({"verify": false, "max_transfer_bytes": 65536}),
        ),
    ));
    assert_eq!(v2["ok"], true);
    assert_eq!(v2["verified"], false);
    assert_eq!(v2["verification_performed"], false);
}

#[test]
fn analysis_json_carries_one_of_the_five_compatibility_levels_with_an_explanation() {
    let ok = parse(&inspect(&mut Cursor::new(disk_image(4 << 20))));
    assert_eq!(ok["compatibility"]["level"], "SUPPORTED");
    assert!(!ok["compatibility"]["explanation"]
        .as_str()
        .unwrap()
        .is_empty());
    let garbage = parse(&inspect(&mut Cursor::new(vec![9u8; 4096])));
    assert_eq!(garbage["compatibility"]["level"], "INVALID_IMAGE");
    let empty = parse(&inspect(&mut Cursor::new(Vec::<u8>::new())));
    // an empty file is either a read error or INVALID_IMAGE, never SUPPORTED
    assert!(empty["ok"] == false || empty["compatibility"]["level"] == "INVALID_IMAGE");
}

#[test]
fn write_protected_drive_is_ineligible_and_never_written() {
    let _g = serial();
    let mut t = MockBotTarget::new(8 << 20, 512);
    t.write_protected = true;
    let mut pt = MockBotTarget::new(8 << 20, 512);
    pt.write_protected = true;
    let p = parse(&probe(pt, info()));
    assert_eq!(p["ok"], true);
    assert_eq!(p["write_protected"], true);
    assert_eq!(p["eligible"], false);
    assert!(p["ineligible_reason"]
        .as_str()
        .unwrap()
        .contains("write-protected"));
    let img = disk_image(4 << 20);
    let req = request(
        p["fingerprint"].as_str().unwrap(),
        p["confirmation_phrase"].as_str().unwrap(),
        json!({}),
    );
    let out = parse(&write_to(&mut t, &img, &req));
    assert_eq!(out["ok"], false);
    assert_eq!(out["error"]["class"], "WriteProtected");
    assert_eq!(out["error"]["target_modified"], false);
    assert!(
        t.storage.iter().all(|&b| b == 0),
        "no byte may reach a write-protected drive"
    );
}

#[test]
fn analysis_json_carries_classification_evidence_and_profile_detail_without_claiming_boot() {
    // a raw disk image with a consistent MBR: VERIFIED_HYBRID by structure, profile detail present
    let v = parse(&inspect(&mut Cursor::new(disk_image(4 << 20))));
    let c = &v["classification"];
    assert_eq!(c["class"], "VERIFIED_HYBRID");
    assert!(["HIGH", "MEDIUM", "LOW"].contains(&c["confidence"].as_str().unwrap()));
    assert!(c["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e.as_str().unwrap().contains("partition table")));
    let limits: Vec<_> = c["limitations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap().to_string())
        .collect();
    assert!(limits
        .iter()
        .any(|l| l.contains("does not prove the drive will boot")));
    assert_eq!(c["boot"]["secure_boot"], "NOT_ASSESSED");
    // the stages after classification are never reported as done by an inspection
    for k in ["prepared", "written", "verified", "boot_tested"] {
        assert_eq!(c["stages"][k], false, "{k}");
    }
    assert_eq!(c["stages"]["classified"], true);
    let p = &v["profile_detail"];
    assert!(p["name"].as_str().unwrap().len() > 3);
    for k in [
        "bios_boot",
        "uefi_boot",
        "secure_boot",
        "external_tools",
        "known_limitations",
        "verification",
    ] {
        assert!(!p[k].as_str().unwrap_or("").is_empty(), "{k}");
    }
    // garbage: UNKNOWN class, no profile detail
    let g = parse(&inspect(&mut Cursor::new(vec![9u8; 4096])));
    assert_eq!(g["classification"]["class"], "UNKNOWN");
    assert!(g["profile_detail"].is_null());
}

#[test]
fn analysis_json_names_the_selected_strategy_and_never_a_fallback() {
    // hybrid raw disk image: raw write is selected and is the only usable candidate
    let v = parse(&inspect(&mut Cursor::new(disk_image(4 << 20))));
    let s = &v["strategy"];
    assert_eq!(s["selected"], "RAW_IMAGE_WRITE");
    assert_eq!(s["fallback"], "none");
    let cands = s["candidates"].as_array().unwrap();
    assert_eq!(cands.len(), 6);
    assert_eq!(cands.iter().filter(|c| c["usable"] == true).count(), 1);
    for c in cands {
        for k in ["id", "name", "status", "why", "output_layout", "firmware"] {
            assert!(!c[k].is_null(), "{k}");
        }
        // an unimplemented strategy is never usable and always says what blocks it
        if c["status"] == "NOT_IMPLEMENTED" {
            assert_eq!(c["usable"], false);
            assert!(!c["blocked_by"].as_str().unwrap_or("").is_empty());
        }
    }
    // garbage: nothing selected, nothing usable
    let g = parse(&inspect(&mut Cursor::new(vec![9u8; 4096])));
    assert!(g["strategy"]["selected"].is_null());
    assert!(g["strategy"]["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["usable"] == false));
    // the selection agrees with the recommendation the writer enforces
    assert_eq!(
        v["recommendation"]["executable"] == true,
        !v["strategy"]["selected"].is_null()
    );
    assert!(v["classification"]["environments"].is_array());
}

// ---- capacity test through the JSON boundary ----

/// Lends a mock target to an operation so its storage can be inspected afterwards.
struct RefT<'a>(&'a mut MockBotTarget);
impl BulkTransport for RefT<'_> {
    fn bulk_out(
        &mut self,
        d: &[u8],
        t: u32,
    ) -> Result<usize, bootforge_usb_protocol::TransportError> {
        self.0.bulk_out(d, t)
    }
    fn bulk_in(
        &mut self,
        b: &mut [u8],
        t: u32,
    ) -> Result<usize, bootforge_usb_protocol::TransportError> {
        self.0.bulk_in(b, t)
    }
    fn clear_halt(&mut self, i: bool) -> Result<(), bootforge_usb_protocol::TransportError> {
        self.0.clear_halt(i)
    }
    fn bot_reset(&mut self) -> Result<(), bootforge_usb_protocol::TransportError> {
        self.0.bot_reset()
    }
}

fn cap_req(fp: &str, phrase: &str, mode: &str) -> String {
    json!({"expected_fingerprint": fp, "typed_phrase": phrase, "mode": mode, "seed": 99u64, "buffer_bytes": 65536}).to_string()
}

#[test]
fn probe_reports_capacity_test_eligibility_and_indicators() {
    let v = parse(&probe(MockBotTarget::new(1 << 20, 512), info()));
    assert_eq!(v["capacity_test_eligible"], true);
    assert!(v["indicators"].is_array());
}

#[test]
fn capacity_test_of_a_genuine_mock_drive_is_verified_and_wipes_ends() {
    let _g = serial();
    let (p, _) = probe_fp(MockBotTarget::new(4 << 20, 512));
    let fp = p["fingerprint"].as_str().unwrap().to_string();
    let mut target = MockBotTarget::new(4 << 20, 512);
    let mut phases = vec![];
    let out = capacity_test(
        RefT(&mut target),
        info(),
        &cap_req(&fp, "ERASE usb:1-2", "FULL"),
        &CancelToken::new(),
        &mut |pr| phases.push(phase_code(pr.phase)),
    );
    let v = parse(&out);
    assert_eq!(v["ok"], true, "{out}");
    assert_eq!(v["verdict"], "VERIFIED_FULL");
    assert_eq!(v["kind"], "CAPACITY_TEST");
    assert!(phases.contains(&1) && phases.contains(&3));
    assert!(target.storage[..1 << 20].iter().all(|&b| b == 0));
}

#[test]
fn capacity_test_wrong_phrase_or_device_writes_nothing() {
    let _g = serial();
    let (p, _) = probe_fp(MockBotTarget::new(2 << 20, 512));
    let fp = p["fingerprint"].as_str().unwrap().to_string();
    let mut t = MockBotTarget::new(2 << 20, 512);
    let out = parse(&capacity_test(
        RefT(&mut t),
        info(),
        &cap_req(&fp, "yes", "QUICK"),
        &CancelToken::new(),
        &mut |_| {},
    ));
    assert_eq!(out["ok"], false);
    assert_eq!(out["error"]["class"], "Preflight");
    assert_eq!(out["error"]["target_modified"], false);
    let out = parse(&capacity_test(
        RefT(&mut t),
        info(),
        &cap_req("deadbeef", "ERASE usb:1-2", "QUICK"),
        &CancelToken::new(),
        &mut |_| {},
    ));
    assert_eq!(out["error"]["class"], "Preflight");
    assert!(t.storage.iter().all(|&b| b == 0), "nothing was written");
}

#[test]
fn capacity_test_rejects_unknown_mode_and_missing_fields() {
    let mut t = MockBotTarget::new(1 << 20, 512);
    let v = parse(&capacity_test(
        RefT(&mut t),
        info(),
        &cap_req("x", "y", "SLOW"),
        &CancelToken::new(),
        &mut |_| {},
    ));
    assert_eq!(v["error"]["class"], "Invalid");
    let v = parse(&capacity_test(
        RefT(&mut t),
        info(),
        "{}",
        &CancelToken::new(),
        &mut |_| {},
    ));
    assert_eq!(v["error"]["class"], "Invalid");
}

// ---- read-only tools through the JSON boundary ----

fn no_writes(t: &MockBotTarget) -> bool {
    // WRITE(10) and WRITE(16)
    !t.opcodes.iter().any(|&o| o == 0x2A || o == 0x8A)
}

fn mbr_with_partition(kind: u8, start: u32, len: u32) -> Vec<u8> {
    let mut s = vec![0u8; 512];
    s[446 + 4] = kind;
    s[446 + 8..446 + 12].copy_from_slice(&start.to_le_bytes());
    s[446 + 12..446 + 16].copy_from_slice(&len.to_le_bytes());
    s[510] = 0x55;
    s[511] = 0xAA;
    s
}

#[test]
fn partition_inspection_is_read_only_and_describes_the_drive() {
    let mut t = MockBotTarget::new(8 << 20, 512);
    t.storage[..512].copy_from_slice(&mbr_with_partition(0x07, 2048, 8000));
    t.storage[2048 * 512 + 3..2048 * 512 + 11].copy_from_slice(b"NTFS    ");
    let v = parse(&inspect_media_json(
        RefT(&mut t),
        info(),
        &CancelToken::new(),
    ));
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["read_only"], true);
    assert_eq!(v["media"]["table"], "MBR");
    assert_eq!(v["media"]["partitions"][0]["filesystem"], "NTFS");
    assert_eq!(v["media"]["partitions"][0]["size_bytes"], 8000 * 512);
    assert_eq!(v["identity"]["vendor_id"], 0x1234);
    assert!(no_writes(&t), "opcodes: {:?}", t.opcodes);
}

#[test]
fn partition_inspection_reports_an_unplugged_drive_with_guidance() {
    let mut t = MockBotTarget::new(8 << 20, 512).with_faults(Faults {
        disconnect_after_commands: Some(6),
        ..Faults::default()
    });
    t.storage[..512].copy_from_slice(&mbr_with_partition(0x07, 2048, 8000));
    let v = parse(&inspect_media_json(
        RefT(&mut t),
        info(),
        &CancelToken::new(),
    ));
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["class"], "Disconnected");
    assert_eq!(v["error"]["target_modified"], false);
    assert!(v["error"]["recovery"]
        .as_str()
        .unwrap()
        .contains("Nothing was changed"));
}

#[test]
fn read_speed_through_the_boundary_is_read_only_cancellable_and_reports_unplugging() {
    let mut t = MockBotTarget::new(8 << 20, 512);
    let v = parse(&read_speed_json(
        RefT(&mut t),
        info(),
        r#"{"max_bytes":4194304,"buffer_bytes":262144}"#,
        &CancelToken::new(),
        &mut |_| {},
    ));
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["bytes_read"], 4 << 20);
    assert!(v["mib_per_s"].as_f64().unwrap() > 0.0);
    assert!(no_writes(&t));
    // cancel part-way
    let c = CancelToken::new();
    let c2 = c.clone();
    let mut t2 = MockBotTarget::new(8 << 20, 512);
    let v = parse(&read_speed_json(
        RefT(&mut t2),
        info(),
        r#"{"max_bytes":8388608,"buffer_bytes":262144}"#,
        &c,
        &mut |p| {
            if p.done_bytes >= 1 << 20 {
                c2.cancel()
            }
        },
    ));
    assert_eq!(v["error"]["class"], "Cancelled");
    // unplugged
    let mut t3 = MockBotTarget::new(8 << 20, 512).with_faults(Faults {
        disconnect_after_commands: Some(8),
        ..Faults::default()
    });
    let v = parse(&read_speed_json(
        RefT(&mut t3),
        info(),
        r#"{"max_bytes":8388608}"#,
        &CancelToken::new(),
        &mut |_| {},
    ));
    assert_eq!(v["error"]["class"], "Disconnected");
    let bad = parse(&read_speed_json(
        RefT(&mut t),
        info(),
        "not json",
        &CancelToken::new(),
        &mut |_| {},
    ));
    assert_eq!(bad["error"]["class"], "Invalid");
}

#[test]
fn boot_media_check_of_a_raw_image_is_data_verified_but_never_boot_verified() {
    let img = disk_image(4 << 20);
    let mut t = MockBotTarget::new(8 << 20, 512);
    t.storage[..img.len()].copy_from_slice(&img);
    let req = r#"{"method":"RawWrite"}"#;
    let v = parse(&verify_media_json(
        RefT(&mut t),
        info(),
        &mut Cursor::new(img.clone()),
        req,
        &CancelToken::new(),
        &mut |_| {},
    ));
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["data_verified"], true);
    assert_eq!(
        v["boot_verified"], false,
        "BootForge cannot prove a drive boots"
    );
    assert_eq!(v["boot_tested"], false);
    assert_eq!(v["detail"]["first_mismatch"], Value::Null);
    assert_eq!(v["media"]["table"], "MBR");
    assert!(no_writes(&t));
    // one flipped byte
    t.storage[1_000_000] ^= 1;
    let v = parse(&verify_media_json(
        RefT(&mut t),
        info(),
        &mut Cursor::new(img.clone()),
        req,
        &CancelToken::new(),
        &mut |_| {},
    ));
    assert_eq!(v["ok"], true);
    assert_eq!(v["data_verified"], false);
    assert_eq!(v["detail"]["first_mismatch"], 1_000_000);
    // a method that differs from the engine's choice is refused, a bad image is refused
    let v = parse(&verify_media_json(
        RefT(&mut t),
        info(),
        &mut Cursor::new(img.clone()),
        r#"{"method":"IsoExtract"}"#,
        &CancelToken::new(),
        &mut |_| {},
    ));
    assert_eq!(v["ok"], false);
    let v = parse(&verify_media_json(
        RefT(&mut t),
        info(),
        &mut Cursor::new(vec![9u8; 4096]),
        req,
        &CancelToken::new(),
        &mut |_| {},
    ));
    assert_eq!(v["ok"], false);
    assert!(no_writes(&t));
}

#[test]
fn boot_media_check_reports_an_unplugged_drive() {
    let img = disk_image(4 << 20);
    let mut t = MockBotTarget::new(8 << 20, 512).with_faults(Faults {
        disconnect_after_commands: Some(10),
        ..Faults::default()
    });
    t.storage[..img.len()].copy_from_slice(&img);
    let v = parse(&verify_media_json(
        RefT(&mut t),
        info(),
        &mut Cursor::new(img),
        r#"{"method":"RawWrite"}"#,
        &CancelToken::new(),
        &mut |_| {},
    ));
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["class"], "Disconnected");
}
