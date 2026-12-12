package android.os;
public class PowerManager {
  public static final int PARTIAL_WAKE_LOCK = 1;
  public WakeLock newWakeLock(int f, String t) {return null;}
  public static class WakeLock { public void acquire(long ms) {} public void release() {} public boolean isHeld() {return false;} }
}
