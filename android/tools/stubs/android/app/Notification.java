package android.app;
import android.content.Context;
public class Notification {
  public static class Action { public static class Builder { public Builder(android.graphics.drawable.Icon i, CharSequence t, PendingIntent p) {} public Action build() {return null;} } }
  public static class Builder {
    public Builder(Context c, String ch) {}
    public Builder setSmallIcon(int i) {return this;} public Builder setContentTitle(CharSequence t) {return this;}
    public Builder setContentText(CharSequence t) {return this;} public Builder setContentIntent(PendingIntent p) {return this;}
    public Builder setOnlyAlertOnce(boolean b) {return this;} public Builder setOngoing(boolean b) {return this;}
    public Builder setAutoCancel(boolean b) {return this;} public Builder setProgress(int m, int p, boolean i) {return this;}
    public Builder addAction(Action a) {return this;} public Notification build() {return null;}
  }
}
