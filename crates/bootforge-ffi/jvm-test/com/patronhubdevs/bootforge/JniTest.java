package com.patronhubdevs.bootforge;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileDescriptor;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.util.Arrays;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

public class JniTest {
    static int failures = 0;
    static void check(boolean ok, String what) {
        System.out.println((ok ? "PASS " : "FAIL ") + what);
        if (!ok) failures++;
    }
    static String find(String json, String key) {
        Matcher m = Pattern.compile("\"" + key + "\":\"([^\"]*)\"").matcher(json);
        return m.find() ? m.group(1) : null;
    }
    /** Raw fd of an open stream (the test deliberately leaks the stream so native owns the fd). */
    static final java.util.List<FileInputStream> LEAKED = new java.util.ArrayList<>();
    static int fdOf(File f) throws Exception {
        FileInputStream in = new FileInputStream(f);
        LEAKED.add(in); // keep reachable: native closes the fd, Java must never also close it
        Field fd = FileDescriptor.class.getDeclaredField("fd");
        fd.setAccessible(true);
        return fd.getInt(in.getFD());
    }

    static byte[] makeImage(int len) {
        byte[] img = new byte[len];
        for (int i = 0; i < len; i++) img[i] = (byte) (i * 17 % 251);
        Arrays.fill(img, 0, 512, (byte) 0);
        img[446] = (byte) 0x80; img[450] = 0x0C;
        img[454] = 0x00; img[455] = 0x08; // start 2048
        int n = len / 512 - 2048;
        img[458] = (byte) n; img[459] = (byte) (n >> 8); img[460] = (byte) (n >> 16); img[461] = (byte) (n >> 24);
        img[510] = 0x55; img[511] = (byte) 0xAA;
        return img;
    }

    static final String INFO = "{\"path\":\"usb:1-2\",\"vendor_id\":4660,\"product_id\":43981,\"serial\":\"JSER1\"}";

    static String req(String fp, String phrase, String extra) {
        return "{\"expected_fingerprint\":\"" + fp + "\",\"typed_phrase\":\"" + phrase + "\",\"image_name\":\"disk.img\",\"expected_image_size\":4194304,\"method\":\"RawWrite\"" + extra + "}";
    }

    public static void main(String[] a) throws Exception {
        check(NativeBridge.nativeVersion().matches("\\d+\\.\\d+\\.\\d+"), "nativeVersion round-trips a version string");

        byte[] img = makeImage(4 << 20);
        File f = File.createTempFile("bf-jni", ".img");
        Files.write(f.toPath(), img);

        String insp = NativeBridge.nativeInspectImage(fdOf(f));
        check(insp.contains("\"executable\":true") && insp.contains("\"container\":\"RawDisk\""), "inspect via raw fd: " + insp.substring(0, Math.min(90, insp.length())));
        check(NativeBridge.nativeInspectImage(-1).contains("\"ok\":false"), "invalid fd rejected");

        MockBotDevice dev = new MockBotDevice(8 << 20);
        String probe = NativeBridge.nativeProbeDevice(dev, INFO);
        String fp = find(probe, "fingerprint");
        check(probe.contains("\"ok\":true") && probe.contains("MockStick") && fp != null, "probe identifies device through Java callbacks");
        check(probe.contains("\"write_protected\":false"), "probe reports write-protect state read from the device (MODE SENSE) over JNI");
        check("ERASE usb:1-2".equals(find(probe, "confirmation_phrase")), "confirmation phrase bound to device path");

        // happy path with progress callbacks
        AtomicInteger calls = new AtomicInteger();
        AtomicInteger lastPhase = new AtomicInteger(-1);
        ProgressListener pl = (phase, done, total) -> { calls.incrementAndGet(); lastPhase.set(phase); };
        String res = NativeBridge.nativeWriteImage(dev, INFO, fdOf(f), req(fp, "ERASE usb:1-2", ",\"max_transfer_bytes\":65536,\"buffer_bytes\":262144"), pl);
        check(res.contains("\"ok\":true") && res.contains("\"verified\":true"), "write+verify succeeds: " + (res.length() > 140 ? res.substring(0, 140) : res));
        check(Arrays.equals(Arrays.copyOf(dev.storage, img.length), img), "bytes on the Java device equal the image");
        check(calls.get() > 3 && lastPhase.get() == 4, "progress listener invoked, ends in Done (" + calls.get() + " calls)");
        check(res.contains("\"boot_tested\":false"), "boot compatibility never claimed");

        // wrong confirmation: nothing written
        MockBotDevice dev2 = new MockBotDevice(8 << 20);
        String bad = NativeBridge.nativeWriteImage(dev2, INFO, fdOf(f), req(fp, "yes", ""), null);
        boolean untouched = true; for (byte b : dev2.storage) if (b != 0) { untouched = false; break; }
        check(bad.contains("\"class\":\"Preflight\"") && untouched, "bad phrase refused, device untouched");

        // different capacity => different fingerprint
        MockBotDevice dev3 = new MockBotDevice(16 << 20);
        String swapped = NativeBridge.nativeWriteImage(dev3, INFO, fdOf(f), req(fp, "ERASE usb:1-2", ""), null);
        check(swapped.contains("target device changed"), "swapped device refused");

        // Java exception inside the transport must not crash the VM
        MockBotDevice dev4 = new MockBotDevice(8 << 20);
        dev4.throwOnBulkOut = true;
        String exc = NativeBridge.nativeProbeDevice(dev4, INFO);
        check(exc.contains("\"ok\":false"), "Java exception in transport becomes an error result");

        // unplug mid-write
        MockBotDevice dev5 = new MockBotDevice(8 << 20);
        dev5.disconnectAfter = 25;
        String unplug = NativeBridge.nativeWriteImage(dev5, INFO, fdOf(f), req(fp, "ERASE usb:1-2", ",\"max_transfer_bytes\":16384"), null);
        check(unplug.contains("Device:Disconnected") && unplug.contains("\"target_modified\":true") && unplug.contains("NOT be considered bootable"), "disconnect propagates across JNI with guidance");

        // cancellation from the listener thread
        MockBotDevice dev6 = new MockBotDevice(8 << 20);
        ProgressListener canceller = (phase, done, total) -> { if (phase == 1 && done >= (1 << 20)) NativeBridge.nativeCancel(); };
        String canc = NativeBridge.nativeWriteImage(dev6, INFO, fdOf(f), req(fp, "ERASE usb:1-2", ",\"buffer_bytes\":262144"), canceller);
        check(canc.contains("\"class\":\"Cancelled\""), "nativeCancel stops the write");

        NativeBridge.nativeClearCancel();

        // read-only tools across JNI
        MockBotDevice devR = new MockBotDevice(8 << 20);
        System.arraycopy(img, 0, devR.storage, 0, img.length);
        String insp2 = NativeBridge.nativeInspectMedia(devR, INFO);
        check(insp2.contains("\"ok\":true") && insp2.contains("\"read_only\":true") && insp2.contains("\"table\":\"MBR\""), "partition inspection over JNI: " + (insp2.length() > 100 ? insp2.substring(0, 100) : insp2));
        String spd = NativeBridge.nativeReadSpeed(devR, INFO, "{\"max_bytes\":2097152,\"buffer_bytes\":262144}", null);
        check(spd.contains("\"kind\":\"READ_SPEED\"") && spd.contains("\"bytes_read\":2097152"), "read speed over JNI");
        String ver = NativeBridge.nativeVerifyMedia(devR, INFO, fdOf(f), "{\"method\":\"RawWrite\"}", null);
        check(ver.contains("\"data_verified\":true") && ver.contains("\"boot_verified\":false"), "media check: data verified, boot never claimed");
        devR.storage[100000] ^= 1;
        String ver2 = NativeBridge.nativeVerifyMedia(devR, INFO, fdOf(f), "{\"method\":\"RawWrite\"}", null);
        check(ver2.contains("\"data_verified\":false") && ver2.contains("\"first_mismatch\":100000"), "media check finds a changed byte");
        check(NativeBridge.nativeVerifyMedia(devR, INFO, -1, "{}", null).contains("\"ok\":false"), "media check with an invalid descriptor is rejected");
        boolean roClean = true; MockBotDevice devU = new MockBotDevice(8 << 20); devU.disconnectAfter = 5;
        check(NativeBridge.nativeInspectMedia(devU, INFO).contains("Disconnected"), "unplugged drive during inspection reported as Disconnected");

        // capacity test across JNI: a genuine Java-side drive is verified, and its ends are cleared
        MockBotDevice devC1 = new MockBotDevice(4 << 20);
        String capOk = NativeBridge.nativeCapacityTest(devC1, INFO, "{\"expected_fingerprint\":\"" + find(NativeBridge.nativeProbeDevice(new MockBotDevice(4 << 20), INFO), "fingerprint") + "\",\"typed_phrase\":\"ERASE usb:1-2\",\"mode\":\"FULL\",\"seed\":5,\"buffer_bytes\":65536}", null);
        check(capOk.contains("\"ok\":true") && capOk.contains("\"verdict\":\"VERIFIED_FULL\""), "capacity test verifies a genuine drive over JNI: " + (capOk.length() > 120 ? capOk.substring(0, 120) : capOk));
        MockBotDevice devC2 = new MockBotDevice(4 << 20);
        String capBad = NativeBridge.nativeCapacityTest(devC2, INFO, "{\"expected_fingerprint\":\"x\",\"typed_phrase\":\"ERASE usb:1-2\",\"mode\":\"QUICK\"}", null);
        boolean capClean = true; for (byte b : devC2.storage) if (b != 0) { capClean = false; break; }
        check(capBad.contains("\"class\":\"Preflight\"") && capClean, "capacity test with wrong fingerprint refused, drive untouched");

        // A cancel requested BEFORE the write registers its token must not be lost.
        MockBotDevice dev8 = new MockBotDevice(8 << 20);
        NativeBridge.nativeCancel();
        String early = NativeBridge.nativeWriteImage(dev8, INFO, fdOf(f), req(fp, "ERASE usb:1-2", ""), null);
        check(early.contains("\"class\":\"Cancelled\""), "cancel requested before registration is applied, not lost");
        NativeBridge.nativeClearCancel();
        MockBotDevice dev9 = new MockBotDevice(8 << 20);
        String afterClear = NativeBridge.nativeWriteImage(dev9, INFO, fdOf(f), req(fp, "ERASE usb:1-2", ""), null);
        check(afterClear.contains("\"ok\":true"), "nativeClearCancel resets a stale cancel request");

        // The image descriptor must be closed on EARLY error paths too (no leak).
        int leakFd = fdOf(f);
        String nullReq = NativeBridge.nativeWriteImage(new MockBotDevice(8 << 20), INFO, leakFd, null, null);
        check(nullReq.contains("\"ok\":false"), "null request is rejected");
        check(!new File("/proc/self/fd/" + leakFd).exists(), "descriptor closed on early error path");
        int leakFd2 = fdOf(f);
        NativeBridge.nativeWriteImage(new MockBotDevice(8 << 20), INFO, leakFd2, "{not json", null);
        check(!new File("/proc/self/fd/" + leakFd2).exists(), "descriptor closed when the request is invalid");

        // listener that throws must not break the write
        MockBotDevice dev7 = new MockBotDevice(8 << 20);
        ProgressListener thrower = (p, d, t) -> { throw new RuntimeException("listener bug"); };
        String thr = NativeBridge.nativeWriteImage(dev7, INFO, fdOf(f), req(fp, "ERASE usb:1-2", ""), thrower);
        check(thr.contains("\"ok\":true"), "exception in progress listener is contained");

        System.out.println(failures == 0 ? "ALL JNI CHECKS PASSED" : failures + " JNI CHECK(S) FAILED");
        Runtime.getRuntime().halt(failures == 0 ? 0 : 1);
    }
}
