package com.patronhubdevs.bootforge;

/** Java twin of the Kotlin interface (identical JNI-visible signatures). */
public interface UsbTransport {
    int bulkOut(byte[] data, int length, int timeoutMs);
    int bulkIn(byte[] buf, int length, int timeoutMs);
    boolean clearHalt(boolean endpointIn);
    boolean botReset();
    int getMaxLun();
}
