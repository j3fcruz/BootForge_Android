package android.content;
public abstract class Context {
  public static final int MODE_PRIVATE = 0; public static final String USB_SERVICE = "usb", POWER_SERVICE = "power";
  public abstract SharedPreferences getSharedPreferences(String n, int m);
  public abstract Context getApplicationContext();
  public abstract String getPackageName();
  public abstract Object getSystemService(String n);
  public final <T> T getSystemService(Class<T> c) {return null;}
  public final String getString(int id) {return "";}
  public android.content.ContentResolver getContentResolver() {return null;}
}
