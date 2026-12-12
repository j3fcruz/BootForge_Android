package android.app;
import android.content.*;
public class PendingIntent {
  public static final int FLAG_MUTABLE = 1 << 25, FLAG_IMMUTABLE = 1 << 26;
  public static PendingIntent getBroadcast(Context c, int r, Intent i, int f) {return null;}
  public static PendingIntent getActivity(Context c, int r, Intent i, int f) {return null;}
  public static PendingIntent getService(Context c, int r, Intent i, int f) {return null;}
}
