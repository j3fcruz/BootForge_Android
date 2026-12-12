package android.content;
public class Intent {
  public Intent() {} public Intent(String a) {} public Intent(Context c, Class<?> k) {}
  public Intent setPackage(String p) {return this;} public Intent setAction(String a) {return this;}
  public String getAction() {return null;} public String getStringExtra(String k) {return null;} public long getLongExtra(String k, long d) {return d;}
  public boolean getBooleanExtra(String k, boolean d) {return d;}
  public Intent putExtra(String k, String v) {return this;} public Intent putExtra(String k, long v) {return this;}
}
