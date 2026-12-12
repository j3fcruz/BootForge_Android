//! `bootforge` command line front end for Windows and Linux.

use bootforge_core::{
    BlockDevice, CancelToken, ConnectionType, DeviceIdentity, FileDevice, Phase, Progress,
    SafetyEngine, TargetPolicy,
};
use bootforge_image::{inspect_image, recommend, ImageReport, Recommendation};
use bootforge_writer::{
    create_media, create_media_extract, ConfirmedWrite, ExtractOptions, WriteOptions,
    METHOD_EXTRACT, METHOD_RAW,
};
use std::fs::File;
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

const USAGE: &str = "\
PatronHubDevs BootForge — bootable USB creation

USAGE:
  bootforge list [--all]
  bootforge inspect <image>
  bootforge sha256 <file>
  bootforge write <image> <device> [options]
  bootforge bench <image> <file-target> [--sizes 1,2,4]

write options:
  --confirm \"ERASE <device>\"  non-interactive confirmation (must match exactly)
  --buffer-mib <n>            transfer buffer, default 1
  --no-verify                 skip read-back verification
  --allow-fixed               permit non-removable disks (never system disks)
  --allow-unserialed          permit drives that report no unique serial (a swap with an
                              identical drive cannot then be detected)
  --unmount                   unmount mounted filesystems on the target first
  --file-target               treat <device> as a disk-image file (created if missing)
";

fn human(n: u64) -> String {
    const U: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", U[i])
    }
}

fn conn(c: ConnectionType) -> &'static str {
    match c {
        ConnectionType::Usb => "USB",
        ConnectionType::Sata => "SATA",
        ConnectionType::Nvme => "NVMe",
        ConnectionType::Mmc => "MMC/SD",
        ConnectionType::Virtual => "Virtual/file",
        ConnectionType::Unknown => "Unknown",
    }
}

fn print_identity(d: &DeviceIdentity) {
    println!(
        "{:<18} {:<10} {:>10}  {:<8} {}{}{}  {} {}{}",
        d.path,
        conn(d.connection),
        human(d.capacity_bytes),
        if d.removable { "removable" } else { "fixed" },
        if d.is_system { "[SYSTEM] " } else { "" },
        d.vendor,
        if d.vendor.is_empty() { "" } else { " " },
        d.model,
        d.serial
            .as_deref()
            .map(|s| format!("serial={s} "))
            .unwrap_or_default(),
        match (d.vendor_id, d.product_id) {
            (Some(v), Some(p)) => format!("usb={v:04x}:{p:04x}"),
            _ => String::new(),
        }
    );
}

fn load_image(path: &str) -> Result<(File, ImageReport, Recommendation), String> {
    let mut f = File::open(path).map_err(|e| format!("cannot open image {path}: {e}"))?;
    let rep = inspect_image(&mut f).map_err(|e| format!("cannot read image {path}: {e}"))?;
    let rec = recommend(&rep);
    Ok((f, rep, rec))
}

fn print_report(r: &ImageReport, rec: &Recommendation) {
    println!(
        "size:        {} ({} bytes)",
        human(r.size_bytes),
        r.size_bytes
    );
    println!("container:   {:?}", r.container);
    if let Some(i) = &r.iso {
        println!(
            "volume:      {:?}  ({} BIOS: {}, UEFI: {})",
            i.volume_id,
            human(i.volume_bytes),
            i.bios_boot,
            i.efi_boot
        );
    }
    println!("partition:   {:?}", r.hybrid);
    println!("os family:   {:?}", r.os);
    if !r.arch.is_empty() {
        println!("arch:        {:?}", r.arch);
    }
    if let Some(w) = &r.windows {
        println!(
            "windows:     install image {:?}{}{}",
            w.install_image,
            if w.install_exceeds_fat32 {
                ", exceeds FAT32 4 GiB limit"
            } else {
                ""
            },
            if w.install_size_uncertain {
                ", size from ISO9660 is uncertain (UDF bridge)"
            } else {
                ""
            }
        );
    }
    println!("raw viable:  {}", r.raw_write_viable);
    for w in &r.warnings {
        println!("warning:     {w}");
    }
    match (rec.profile, rec.method) {
        (Some(p), Some(m)) => println!(
            "profile:     {p:?} via {m:?} (executable in this build: {})",
            rec.executable
        ),
        _ => println!("profile:     none"),
    }
    for reason in &rec.reasons {
        println!("  - {reason}");
    }
    let sel = bootforge_image::select_strategy(r, rec);
    match sel.selected {
        Some(id) => println!(
            "strategy:    {} ({}; no fallback)",
            bootforge_image::strategy(id).name,
            id.as_str()
        ),
        None => println!("strategy:    none (nothing will be written; no fallback)"),
    }
    for c in sel.missing_strategies() {
        let st = bootforge_image::strategy(c.id);
        println!(
            "  needs:     {} - not in this build: {}",
            st.name,
            st.blocked_by.unwrap_or("")
        );
    }
    let envs = bootforge_image::environments(r);
    if !envs.is_empty() {
        println!("boot envs:   {}", envs.join(", "));
    }
    let c = bootforge_image::classify(r, rec);
    println!(
        "class:       {} (confidence {}){}",
        c.class.as_str(),
        c.confidence.as_str(),
        c.family
            .as_ref()
            .map(|f| format!(", family hint: {f}"))
            .unwrap_or_default()
    );
    for e in &c.evidence {
        println!("  evidence:    {e}");
    }
    for l in &c.limitations {
        println!("  limitation:  {l}");
    }
    if let Some(id) = rec.profile {
        let p = bootforge_image::profile::profile(id);
        println!("profile detail ({}):", p.name);
        println!("  BIOS:        {}", p.bios_boot);
        println!("  UEFI:        {}", p.uefi_boot);
        println!("  Secure Boot: {}", p.secure_boot);
        println!("  tools:       {}", p.external_tools);
        println!("  limits:      {}", p.known_limitations);
    }
}

struct Opts {
    confirm: Option<String>,
    buffer_mib: usize,
    verify: bool,
    allow_fixed: bool,
    allow_unserialed: bool,
    unmount: bool,
    file_target: bool,
}

fn parse_write_opts(args: &[String]) -> Result<(Vec<String>, Opts), String> {
    let mut o = Opts {
        confirm: None,
        buffer_mib: 1,
        verify: true,
        allow_fixed: false,
        allow_unserialed: false,
        unmount: false,
        file_target: false,
    };
    let mut pos = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--confirm" => o.confirm = Some(it.next().ok_or("--confirm needs a value")?.clone()),
            "--buffer-mib" => {
                o.buffer_mib = it
                    .next()
                    .ok_or("--buffer-mib needs a value")?
                    .parse()
                    .map_err(|_| "bad --buffer-mib")?;
                if !(1..=64).contains(&o.buffer_mib) {
                    return Err("--buffer-mib must be 1..=64".into());
                }
            }
            "--no-verify" => o.verify = false,
            "--allow-fixed" => o.allow_fixed = true,
            "--allow-unserialed" => o.allow_unserialed = true,
            "--unmount" => o.unmount = true,
            "--file-target" => o.file_target = true,
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ => pos.push(a.clone()),
        }
    }
    Ok((pos, o))
}

struct ProgressPrinter {
    last: Instant,
    phase: Option<Phase>,
}
impl ProgressPrinter {
    fn new() -> Self {
        Self {
            last: Instant::now() - Duration::from_secs(1),
            phase: None,
        }
    }
    fn update(&mut self, p: Progress) {
        let changed = self.phase != Some(p.phase);
        if !changed
            && self.last.elapsed() < Duration::from_millis(250)
            && p.done_bytes != p.total_bytes
        {
            return;
        }
        self.last = Instant::now();
        self.phase = Some(p.phase);
        let pct = if p.total_bytes == 0 {
            100.0
        } else {
            p.done_bytes as f64 * 100.0 / p.total_bytes as f64
        };
        eprint!(
            "\r{:<10} {:>5.1}%  {} / {}   ",
            format!("{:?}", p.phase),
            pct,
            human(p.done_bytes),
            human(p.total_bytes)
        );
        if p.phase == Phase::Done || (p.done_bytes == p.total_bytes && p.phase != Phase::Writing) {
            eprintln!();
        }
    }
}

fn cmd_write(args: &[String]) -> Result<(), String> {
    let (pos, o) = parse_write_opts(args)?;
    let [image, device] = pos.as_slice() else {
        return Err("write needs <image> <device>".into());
    };
    let image_name = Path::new(image)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (mut src, report, rec) = load_image(image)?;
    print_report(&report, &rec);
    let (method_name, extract) = match (rec.executable, rec.method) {
        (true, Some(bootforge_image::CreationMethod::RawWrite)) => (METHOD_RAW, false),
        (true, Some(bootforge_image::CreationMethod::IsoExtract)) => (METHOD_EXTRACT, true),
        _ => {
            return Err(format!(
                "this image cannot be written by this build: {}",
                rec.reasons.join("; ")
            ))
        }
    };

    let policy = TargetPolicy {
        allow_fixed_disks: o.allow_fixed,
        allow_virtual: o.file_target,
        allow_unserialed: o.allow_unserialed,
    };
    // Resolve the target identity first; the device itself is only opened
    // after the user has confirmed.
    let (identity, file_dev): (DeviceIdentity, Option<FileDevice>) = if o.file_target {
        let len = if Path::new(device).exists() {
            None
        } else {
            // an extracted FAT32 volume needs room beyond the image size (and FAT32's own minimum)
            let want = if extract {
                report.size_bytes.max(64 << 20)
            } else {
                report.size_bytes
            };
            Some(want.div_ceil(1 << 20) << 20)
        };
        let fd = FileDevice::open_image(Path::new(device), len).map_err(|e| e.to_string())?;
        (fd.device_identity(), Some(fd))
    } else {
        let id = bootforge_device::enumerate()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|d| &d.path == device)
            .ok_or_else(|| {
                format!("{device} is not a known physical disk (see `bootforge list --all`)")
            })?;
        (id, None)
    };
    SafetyEngine::validate_target(&identity, report.size_bytes, &policy)
        .map_err(|e| e.to_string())?;

    println!("\n=== DESTRUCTIVE OPERATION ===");
    println!("Target:        {} {}", identity.vendor, identity.model);
    println!("Device:        {}", identity.path);
    println!("Capacity:      {}", human(identity.capacity_bytes));
    println!("Connection:    {}", conn(identity.connection));
    println!(
        "Image:         {} ({})",
        image_name,
        human(report.size_bytes)
    );
    println!("Method:        {:?}", rec.method.unwrap());
    println!(
        "ALL EXISTING DATA ON {} WILL BE PERMANENTLY DESTROYED.",
        identity.path
    );
    let phrase = SafetyEngine::confirmation_phrase(&identity);
    let typed = match &o.confirm {
        Some(c) => c.clone(),
        None if std::io::stdin().is_terminal() => {
            print!("Type \"{phrase}\" to continue: ");
            std::io::stdout().flush().ok();
            let mut l = String::new();
            std::io::stdin()
                .lock()
                .read_line(&mut l)
                .map_err(|e| e.to_string())?;
            l
        }
        None => {
            return Err(format!(
                "no terminal; pass --confirm \"{phrase}\" to authorise"
            ))
        }
    };
    let token = SafetyEngine::confirm(
        &identity,
        &image_name,
        report.size_bytes,
        method_name,
        &typed,
    )
    .map_err(|e| e.to_string())?;

    let mut dev: Box<dyn BlockDevice> = match file_dev {
        Some(fd) => Box::new(fd),
        None => {
            let opened =
                bootforge_device::open_target(&identity, o.unmount).map_err(|e| e.to_string())?;
            for n in &opened.notes {
                println!("note: {n}");
            }
            opened.device
        }
    };

    let req = ConfirmedWrite {
        image_name: &image_name,
        report: &report,
        recommendation: &rec,
        token: &token,
        policy,
    };
    let opts = WriteOptions {
        buffer_bytes: o.buffer_mib << 20,
        verify: o.verify,
        clear_stale_gpt_backup: true,
    };
    let cancel = CancelToken::new();
    let mut pp = ProgressPrinter::new();
    if extract {
        let eopts = ExtractOptions {
            verify: o.verify,
            buffer_bytes: o.buffer_mib << 20,
        };
        return match create_media_extract(&req, &mut src, &mut dev, &eopts, &cancel, &mut |p| {
            pp.update(p)
        }) {
            Ok(r) => {
                eprintln!();
                println!(
                    "Extracted:     {} files, {} folders ({}) from {} into a new GPT + FAT32 EFI System Partition",
                    r.files,
                    r.directories,
                    human(r.bytes_copied),
                    r.source_filesystem
                );
                println!("Volume label:  {}", r.volume_label);
                match &r.verification {
                    Some(v) => println!(
                        "Verification:  PASSED — partition table and FAT32 structure re-parsed; {} files ({}) re-read and SHA-256 matched",
                        v.files,
                        human(v.bytes)
                    ),
                    None => println!("Verification:  NOT PERFORMED (--no-verify): media is UNVERIFIED"),
                }
                println!("Note: UEFI boot only (no legacy BIOS boot code). Verification proves the files are intact, not that the media boots.");
                Ok(())
            }
            Err(e) => {
                eprintln!();
                Err(format!("{e}\n{}", e.recovery_guidance()))
            }
        };
    }
    let res = create_media(&req, &mut src, &mut dev, &opts, &cancel, &mut |p| {
        pp.update(p)
    });
    match res {
        Ok(r) => {
            eprintln!();
            println!(
                "Written:       {} in {:.1}s ({:.1} MiB/s)",
                human(r.image_bytes),
                r.write_seconds,
                r.write_mib_per_s
            );
            println!("SHA-256:       {}", r.source_sha256);
            match &r.verification {
                Some(v) => println!(
                    "Verification:  PASSED — {} read back and compared byte-for-byte",
                    human(v.bytes_verified)
                ),
                None => println!("Verification:  NOT PERFORMED (--no-verify)"),
            }
            println!(
                "Note: a matching read-back proves the data was written, not that the media boots."
            );
            Ok(())
        }
        Err(e) => {
            eprintln!();
            Err(format!("{e}\n{}", e.recovery_guidance()))
        }
    }
}

fn cmd_bench(args: &[String]) -> Result<(), String> {
    let mut sizes = vec![1usize, 2, 4];
    let mut pos = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--sizes" {
            sizes = it
                .next()
                .ok_or("--sizes needs a value")?
                .split(',')
                .map(|s| s.parse::<usize>().map_err(|_| format!("bad size {s}")))
                .collect::<Result<_, _>>()?;
        } else {
            pos.push(a.clone());
        }
    }
    let [image, target] = pos.as_slice() else {
        return Err("bench needs <image> <file-target>".into());
    };
    let mut src = File::open(image).map_err(|e| e.to_string())?;
    let len = src.metadata().map_err(|e| e.to_string())?.len();
    println!("buffer   write MiB/s   (target {target}; file targets only — block-device throughput depends on the drive)");
    for mib in sizes {
        let mut dev = FileDevice::open_image(Path::new(target), Some(len.div_ceil(1 << 20) << 20))
            .map_err(|e| e.to_string())?;
        let opts = WriteOptions {
            buffer_bytes: mib << 20,
            verify: false,
            clear_stale_gpt_backup: false,
        };
        let r = bootforge_writer::write_raw(
            &mut src,
            len,
            &mut dev,
            &opts,
            &CancelToken::new(),
            &mut |_| {},
        )
        .map_err(|e| e.to_string())?;
        println!("{:>4} MiB  {:>10.1}", mib, r.write_mib_per_s);
    }
    Ok(())
}

fn run(args: Vec<String>) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("list") => {
            let all = args.iter().any(|a| a == "--all");
            for d in bootforge_device::enumerate().map_err(|e| e.to_string())? {
                if all || (!d.is_system && d.removable) {
                    print_identity(&d);
                }
            }
            Ok(())
        }
        Some("inspect") => {
            let p = args.get(1).ok_or("inspect needs <image>")?;
            let (_, r, rec) = load_image(p)?;
            print_report(&r, &rec);
            Ok(())
        }
        Some("sha256") => {
            let p = args.get(1).ok_or("sha256 needs <file>")?;
            let mut f = File::open(p).map_err(|e| e.to_string())?;
            println!(
                "{}  {}",
                bootforge_verify::sha256_reader(&mut f).map_err(|e| e.to_string())?,
                p
            );
            Ok(())
        }
        Some("write") => cmd_write(&args[1..]),
        Some("bench") => cmd_bench(&args[1..]),
        Some("--help") | Some("-h") | Some("help") => {
            print!("{USAGE}");
            Ok(())
        }
        _ => Err(format!("unknown or missing command\n\n{USAGE}")),
    }
}

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}
