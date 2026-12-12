package org.json;
import java.util.ArrayList;
import java.util.List;
/** Host-side stand-in for android.org.json (check harness only; Android supplies the real one). */
public class JSONArray {
    final List<Object> items = new ArrayList<>();
    public JSONArray() {}
    public int length() { return items.size(); }
    public Object get(int i) { if (i < 0 || i >= items.size()) throw new JSONException("Index " + i); return items.get(i); }
    public String getString(int i) { Object o = get(i); return o instanceof String ? (String) o : String.valueOf(o); }
    public JSONObject getJSONObject(int i) { Object o = get(i); if (o instanceof JSONObject) return (JSONObject) o; throw new JSONException("Index " + i + " not an object"); }
    public JSONArray put(Object o) { items.add(o); return this; }
    @Override public String toString() {
        StringBuilder sb = new StringBuilder("[");
        for (int i = 0; i < items.size(); i++) { if (i > 0) sb.append(','); sb.append(JSONObject.render(items.get(i))); }
        return sb.append(']').toString();
    }
}
