package android.hardware.usb;
import java.util.HashMap;
public class UsbManager {
  public static final String ACTION_USB_DEVICE_ATTACHED = "a", ACTION_USB_DEVICE_DETACHED = "d", EXTRA_PERMISSION_GRANTED = "permission";
  public HashMap<String, UsbDevice> getDeviceList() {return null;}
  public boolean hasPermission(UsbDevice d) {return false;}
  public void requestPermission(UsbDevice d, android.app.PendingIntent pi) {}
  public UsbDeviceConnection openDevice(UsbDevice d) {return null;}
}
