package android.app;
import android.content.*;
public abstract class Service extends Context {
  public static final int START_NOT_STICKY = 2, STOP_FOREGROUND_DETACH = 2;
  public abstract android.os.IBinder onBind(Intent i);
  public int onStartCommand(Intent i, int flags, int id) {return 0;}
  public final void startForeground(int id, Notification n) {} public final void startForeground(int id, Notification n, int type) {}
  public final void stopForeground(int f) {} public final void stopSelf() {}
  public SharedPreferences getSharedPreferences(String n, int m) {return null;}
  public Context getApplicationContext() {return this;} public String getPackageName() {return "";}
  public Object getSystemService(String n) {return null;}
}
