package org.json;
import java.util.LinkedHashMap;
import java.util.Map;
/** Host-side stand-in for android.org.json with a strict RFC 8259 parser (check harness only). */
public class JSONObject {
    public static final Object NULL = new Object() {
        @Override public boolean equals(Object o) { return o == this || o == null; }
        @Override public int hashCode() { return 0; }
        @Override public String toString() { return "null"; }
    };
    final Map<String, Object> map = new LinkedHashMap<>();

    public JSONObject() {}
    public JSONObject(String src) {
        Parser p = new Parser(src);
        Object v = p.value();
        p.ws();
        if (!(v instanceof JSONObject) || p.i != src.length()) throw new JSONException("not an object");
        map.putAll(((JSONObject) v).map);
    }
    public JSONObject put(String k, Object v) { map.put(k, v == null ? NULL : v); return this; }
    public boolean has(String k) { return map.containsKey(k); }
    public boolean isNull(String k) { Object o = map.get(k); return o == null || o == NULL; }
    private Object req(String k) { if (!map.containsKey(k)) throw new JSONException("No value for " + k); return map.get(k); }
    public String getString(String k) { Object o = req(k); return o instanceof String ? (String) o : String.valueOf(o); }
    public String optString(String k, String d) { Object o = map.get(k); return (o == null || o == NULL) ? d : String.valueOf(o); }
    public String optString(String k) { return optString(k, ""); }
    public long getLong(String k) { Object o = req(k); if (o instanceof Number) return ((Number) o).longValue(); throw new JSONException(k + " not a number"); }
    public long optLong(String k, long d) { Object o = map.get(k); return o instanceof Number ? ((Number) o).longValue() : d; }
    public int optInt(String k, int d) { Object o = map.get(k); return o instanceof Number ? ((Number) o).intValue() : d; }
    public int getInt(String k) { return (int) getLong(k); }
    public double getDouble(String k) { Object o = req(k); if (o instanceof Number) return ((Number) o).doubleValue(); throw new JSONException(k + " not a number"); }
    public double optDouble(String k, double d) { Object o = map.get(k); return o instanceof Number ? ((Number) o).doubleValue() : d; }
    public boolean getBoolean(String k) { Object o = req(k); if (o instanceof Boolean) return (Boolean) o; throw new JSONException(k + " not a boolean"); }
    public boolean optBoolean(String k, boolean d) { Object o = map.get(k); return o instanceof Boolean ? (Boolean) o : d; }
    public JSONObject getJSONObject(String k) { Object o = req(k); if (o instanceof JSONObject) return (JSONObject) o; throw new JSONException(k + " not an object"); }
    public JSONObject optJSONObject(String k) { Object o = map.get(k); return o instanceof JSONObject ? (JSONObject) o : null; }
    public JSONArray optJSONArray(String k) { Object o = map.get(k); return o instanceof JSONArray ? (JSONArray) o : null; }

    static String render(Object v) {
        if (v == null || v == NULL) return "null";
        if (v instanceof String) return quote((String) v);
        return String.valueOf(v);
    }
    static String quote(String s) {
        StringBuilder sb = new StringBuilder("\"");
        for (char c : s.toCharArray()) {
            switch (c) {
                case '"': sb.append("\\\""); break;
                case '\\': sb.append("\\\\"); break;
                case '\n': sb.append("\\n"); break;
                case '\r': sb.append("\\r"); break;
                case '\t': sb.append("\\t"); break;
                default: if (c < 0x20) sb.append(String.format("\\u%04x", (int) c)); else sb.append(c);
            }
        }
        return sb.append('"').toString();
    }
    @Override public String toString() {
        StringBuilder sb = new StringBuilder("{");
        boolean first = true;
        for (Map.Entry<String, Object> e : map.entrySet()) {
            if (!first) sb.append(','); first = false;
            sb.append(quote(e.getKey())).append(':').append(render(e.getValue()));
        }
        return sb.append('}').toString();
    }

    static final class Parser {
        final String s; int i = 0;
        Parser(String s) { this.s = s; }
        void ws() { while (i < s.length() && Character.isWhitespace(s.charAt(i))) i++; }
        Object value() {
            ws();
            if (i >= s.length()) throw new JSONException("eof");
            char c = s.charAt(i);
            if (c == '{') return object();
            if (c == '[') return array();
            if (c == '"') return string();
            if (s.startsWith("true", i)) { i += 4; return Boolean.TRUE; }
            if (s.startsWith("false", i)) { i += 5; return Boolean.FALSE; }
            if (s.startsWith("null", i)) { i += 4; return NULL; }
            int st = i;
            while (i < s.length() && "+-0123456789.eE".indexOf(s.charAt(i)) >= 0) i++;
            if (st == i) throw new JSONException("bad token at " + i);
            String n = s.substring(st, i);
            try { return (n.contains(".") || n.contains("e") || n.contains("E")) ? (Object) Double.valueOf(n) : (Object) Long.valueOf(n); }
            catch (NumberFormatException e) { throw new JSONException("bad number " + n); }
        }
        JSONObject object() {
            JSONObject o = new JSONObject(); i++; ws();
            if (s.charAt(i) == '}') { i++; return o; }
            while (true) {
                ws(); String k = string(); ws();
                if (s.charAt(i++) != ':') throw new JSONException("expected :");
                o.map.put(k, value()); ws();
                char c = s.charAt(i++);
                if (c == '}') return o;
                if (c != ',') throw new JSONException("expected , or }");
            }
        }
        JSONArray array() {
            JSONArray a = new JSONArray(); i++; ws();
            if (s.charAt(i) == ']') { i++; return a; }
            while (true) {
                a.items.add(value()); ws();
                char c = s.charAt(i++);
                if (c == ']') return a;
                if (c != ',') throw new JSONException("expected , or ]");
            }
        }
        String string() {
            if (s.charAt(i) != '"') throw new JSONException("expected string at " + i);
            i++; StringBuilder sb = new StringBuilder();
            while (true) {
                char c = s.charAt(i++);
                if (c == '"') return sb.toString();
                if (c == '\\') {
                    char e = s.charAt(i++);
                    switch (e) {
                        case 'n': sb.append('\n'); break; case 't': sb.append('\t'); break; case 'r': sb.append('\r'); break;
                        case 'b': sb.append('\b'); break; case 'f': sb.append('\f'); break;
                        case 'u': sb.append((char) Integer.parseInt(s.substring(i, i + 4), 16)); i += 4; break;
                        default: sb.append(e);
                    }
                } else sb.append(c);
            }
        }
    }
}
