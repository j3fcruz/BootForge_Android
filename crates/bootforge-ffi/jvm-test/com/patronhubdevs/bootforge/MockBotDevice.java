package com.patronhubdevs.bootforge;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;

/** Minimal Bulk-Only mass-storage target implemented in Java (test double). */
public final class MockBotDevice implements UsbTransport {
    public final byte[] storage;
    final int bs = 512;
    byte[] inData = new byte[0];
    byte[] csw = null;
    byte[] pendingCbw = null;
    byte[] outBuf = null;
    int outHave = 0;
    byte[] sense = new byte[18];
    public int commands = 0;
    public boolean throwOnBulkOut = false;
    public boolean disconnected = false;
    public int disconnectAfter = -1;
    public int resets = 0;

    public MockBotDevice(int capacity) { storage = new byte[capacity]; }

    static long u32(byte[] b, int o) { return ByteBuffer.wrap(b, o, 4).order(ByteOrder.LITTLE_ENDIAN).getInt() & 0xFFFFFFFFL; }
    static long be32(byte[] b, int o) { return ByteBuffer.wrap(b, o, 4).order(ByteOrder.BIG_ENDIAN).getInt() & 0xFFFFFFFFL; }

    public int bulkOut(byte[] data, int length, int timeoutMs) {
        if (throwOnBulkOut) throw new IllegalStateException("simulated transport crash");
        if (disconnected) return -3;
        if (pendingCbw != null) {
            System.arraycopy(data, 0, outBuf, outHave, length);
            outHave += length;
            if (outHave >= outBuf.length) { exec(pendingCbw, outBuf); pendingCbw = null; }
            return length;
        }
        if (length != 31) return -2;
        byte[] cbw = Arrays.copyOf(data, 31);
        if (u32(cbw, 0) != 0x43425355L) return -2;
        if (disconnectAfter >= 0 && commands >= disconnectAfter) { disconnected = true; return -3; }
        commands++;
        long dl = u32(cbw, 8);
        boolean in = (cbw[12] & 0x80) != 0;
        if (dl > 0 && !in) { pendingCbw = cbw; outBuf = new byte[(int) dl]; outHave = 0; }
        else exec(cbw, null);
        return length;
    }

    void setSense(int key, int asc) { sense = new byte[18]; sense[0] = 0x70; sense[2] = (byte) key; sense[7] = 10; sense[12] = (byte) asc; }

    void finish(byte[] cbw, boolean failed, long residue) {
        ByteBuffer b = ByteBuffer.allocate(13).order(ByteOrder.LITTLE_ENDIAN);
        b.putInt(0x53425355).putInt((int) u32(cbw, 4)).putInt((int) residue).put((byte) (failed ? 1 : 0));
        csw = b.array();
    }

    void exec(byte[] cbw, byte[] out) {
        int op = cbw[15] & 0xFF;
        long dl = u32(cbw, 8);
        byte[] c = Arrays.copyOfRange(cbw, 15, 31);
        switch (op) {
            case 0x00: finish(cbw, false, 0); break;
            case 0x12: {
                byte[] d = new byte[36]; Arrays.fill(d, (byte) ' ');
                d[0] = 0; d[1] = (byte) 0x80; d[2] = 6; d[3] = 2; d[4] = 31;
                System.arraycopy("JAVA".getBytes(), 0, d, 8, 4);
                System.arraycopy("MockStick".getBytes(), 0, d, 16, 9);
                inData = d; finish(cbw, false, dl - 36); break;
            }
            case 0x1A: inData = new byte[] {3, 0, 0, 0}; finish(cbw, false, dl - 4); break; // MODE SENSE(6): writable
            case 0x25: {
                ByteBuffer b = ByteBuffer.allocate(8).order(ByteOrder.BIG_ENDIAN);
                b.putInt(storage.length / bs - 1).putInt(bs); inData = b.array(); finish(cbw, false, 0); break;
            }
            case 0x28: {
                long lba = be32(c, 2); int n = ((c[7] & 0xFF) << 8) | (c[8] & 0xFF);
                inData = Arrays.copyOfRange(storage, (int) (lba * bs), (int) ((lba + n) * bs)); finish(cbw, false, 0); break;
            }
            case 0x2A: {
                long lba = be32(c, 2);
                System.arraycopy(out, 0, storage, (int) (lba * bs), out.length); finish(cbw, false, 0); break;
            }
            case 0x35: finish(cbw, false, 0); break;
            case 0x03: inData = Arrays.copyOf(sense, 18); sense = new byte[18]; finish(cbw, false, dl - 18); break;
            default: setSense(5, 0x20); finish(cbw, true, 0);
        }
    }

    public int bulkIn(byte[] buf, int length, int timeoutMs) {
        if (disconnected) return -3;
        if (inData.length > 0) {
            int n = Math.min(length, inData.length);
            System.arraycopy(inData, 0, buf, 0, n);
            inData = new byte[0];
            return n;
        }
        if (csw != null) { System.arraycopy(csw, 0, buf, 0, 13); csw = null; return 13; }
        return -1;
    }

    public boolean clearHalt(boolean in) { return !disconnected; }
    public boolean botReset() { resets++; pendingCbw = null; csw = null; inData = new byte[0]; return !disconnected; }
    public int getMaxLun() { return 0; }
}
