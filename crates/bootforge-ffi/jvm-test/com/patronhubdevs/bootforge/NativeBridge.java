package com.patronhubdevs.bootforge;

/** Java twin of the Kotlin NativeBridge object (static natives). */
public final class NativeBridge {
    static { System.loadLibrary("bootforge_ffi"); }
    public static native String nativeVersion();
    public static native String nativeInspectImage(int fd);
    public static native String nativeProbeDevice(UsbTransport t, String infoJson);
    public static native String nativeWriteImage(UsbTransport t, String infoJson, int imageFd, String requestJson, ProgressListener l);
    public static native String nativeCapacityTest(UsbTransport t, String infoJson, String requestJson, ProgressListener l);
    public static native String nativeInspectMedia(UsbTransport t, String infoJson);
    public static native String nativeReadSpeed(UsbTransport t, String infoJson, String requestJson, ProgressListener l);
    public static native String nativeVerifyMedia(UsbTransport t, String infoJson, int imageFd, String requestJson, ProgressListener l);
    public static native void nativeCancel();
    public static native void nativeClearCancel();
}
