package android.hardware.usb;
public class UsbDeviceConnection {
  public boolean claimInterface(UsbInterface i, boolean force) {return true;}
  public boolean releaseInterface(UsbInterface i) {return true;}
  public boolean setInterface(UsbInterface i) {return true;}
  public int bulkTransfer(UsbEndpoint e, byte[] b, int off, int len, int timeout) {return 0;}
  public int controlTransfer(int rt, int r, int v, int i, byte[] b, int len, int timeout) {return 0;}
  public void close() {}
}
