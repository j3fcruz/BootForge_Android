package com.patronhubdevs.bootforge

/**
 * JNI boundary to the Rust engine (libbootforge_ffi.so). Everything structured
 * crosses as JSON; see crates/bootforge-ffi/src/jni_glue.rs for the contract.
 *
 * Loading can fail (missing ABI, corrupt install). That is captured in [loadError]
 * instead of crashing, and every caller must check [available] before a native call;
 * destructive operations are refused while the engine is unavailable.
 */
object NativeBridge {
    /** Null when the library loaded; otherwise why it did not. */
    @JvmStatic
    val loadError: String? = try {
        System.loadLibrary("bootforge_ffi")
        null
    } catch (t: Throwable) {
        "${t.javaClass.simpleName}: ${t.message}"
    }

    @JvmStatic
    val available: Boolean get() = loadError == null

    @JvmStatic external fun nativeVersion(): String

    /** Takes ownership of [fd] (use ParcelFileDescriptor.detachFd()); it is closed natively. */
    @JvmStatic external fun nativeInspectImage(fd: Int): String

    @JvmStatic external fun nativeProbeDevice(transport: UsbTransport, infoJson: String): String

    /** Blocking. Takes ownership of [imageFd] (closed on every path). Run on a worker thread. */
    @JvmStatic external fun nativeWriteImage(
        transport: UsbTransport,
        infoJson: String,
        imageFd: Int,
        requestJson: String,
        listener: ProgressListener?,
    ): String

    /**
     * Blocking. Erases the drive while measuring whether it really stores the capacity it reports.
     * Same authorisation as a write (fingerprint + typed phrase) plus `mode` QUICK or FULL.
     */
    @JvmStatic external fun nativeCapacityTest(
        transport: UsbTransport,
        infoJson: String,
        requestJson: String,
        listener: ProgressListener?,
    ): String

    /** Read-only. Partition table, partitions, file systems and boot files of the drive. */
    @JvmStatic external fun nativeInspectMedia(transport: UsbTransport, infoJson: String): String

    /** Read-only. Sequential read speed from the start of the drive. */
    @JvmStatic external fun nativeReadSpeed(
        transport: UsbTransport,
        infoJson: String,
        requestJson: String,
        listener: ProgressListener?,
    ): String

    /** Read-only. Compares the drive with the source image. Takes ownership of [imageFd] (closed natively). */
    @JvmStatic external fun nativeVerifyMedia(
        transport: UsbTransport,
        infoJson: String,
        imageFd: Int,
        requestJson: String,
        listener: ProgressListener?,
    ): String

    /**
     * Requests cancellation. Remembered if the write has not registered its token yet, so a
     * request made right after start is applied as soon as the write begins.
     */
    @JvmStatic external fun nativeCancel()

    /** Resets a stale cancel request; called once before an operation becomes cancellable. */
    @JvmStatic external fun nativeClearCancel()
}
