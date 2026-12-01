package com.stepx.companion.app;

import android.content.ComponentName;
import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.content.pm.ServiceInfo;
import android.database.Cursor;
import android.net.Uri;
import android.os.Binder;
import android.os.Build;
import android.os.Bundle;
import android.util.Base64;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.TreeMap;
import java.util.TreeSet;
import org.json.JSONArray;
import org.json.JSONObject;
import org.json.JSONTokener;

/** Returns only service and tool names advertised to PackageManager. Never binds to a service. */
public final class McpDirectoryProvider extends ContentProvider {
    static final String ACTION = "com.stepos.mcp.sdk.TOOLS_SERVICE";

    @Override public boolean onCreate() { return true; }

    private static JSONArray declaredTools(Context context, ServiceInfo service) {
        int resource = service.metaData == null ? 0 : service.metaData.getInt("mcp.tools", 0);
        if (resource == 0) return null;
        try (InputStream in = context.getPackageManager().getResourcesForApplication(service.applicationInfo)
                 .openRawResource(resource)) {
            ByteArrayOutputStream data = new ByteArrayOutputStream();
            byte[] buffer = new byte[8192];
            for (int n; (n = in.read(buffer)) != -1;) {
                if (data.size() + n > 1024 * 1024) return null;
                data.write(buffer, 0, n);
            }
            Object parsed = new JSONTokener(data.toString("UTF-8")).nextValue();
            JSONArray entries = parsed instanceof JSONObject ? ((JSONObject)parsed).optJSONArray("tools")
                : parsed instanceof JSONArray ? (JSONArray)parsed : null;
            if (entries == null || entries.length() > 2048) return null;
            TreeSet<String> names = new TreeSet<>();
            for (int i = 0; i < entries.length(); i++) {
                JSONObject entry = entries.optJSONObject(i);
                if (entry == null) return null;
                String name = entry.optString("name", "");
                if (name.isEmpty() || name.length() > 200) return null;
                names.add(name);
            }
            return new JSONArray(names);
        } catch (Exception unavailable) {
            return null;
        }
    }

    @Override public Bundle call(String method, String arg, Bundle extras) {
        if (Binder.getCallingUid() != 2000 || !"list".equals(method) || arg != null) {
            throw new SecurityException("An authorized ADB connection is required");
        }
        long caller = Binder.clearCallingIdentity();
        try {
            Context context = getContext();
            PackageManager pm = context.getPackageManager();
            TreeMap<String, JSONObject> directory = new TreeMap<>();
            for (ResolveInfo resolved : pm.queryIntentServices(new Intent(ACTION), PackageManager.GET_META_DATA)) {
                ServiceInfo service = resolved.serviceInfo;
                if (service == null || !service.enabled || !service.exported) continue;
                String component = new ComponentName(service.packageName, service.name).flattenToShortString();
                JSONObject row = new JSONObject();
                row.put("id", component);
                row.put("label", service.applicationInfo.loadLabel(pm).toString());
                row.put("permission", service.permission == null ? "" : service.permission);
                JSONArray tools = declaredTools(context, service);
                if (tools != null) row.put("tools", tools);
                directory.put(component, row);
            }
            JSONObject result = new JSONObject();
            result.put("build", Build.VERSION.INCREMENTAL);
            result.put("services", new JSONArray(directory.values()));
            byte[] bytes = result.toString().getBytes(StandardCharsets.UTF_8);
            if (bytes.length > 384 * 1024) throw new IllegalStateException("Directory exceeds IPC limit");
            Bundle out = new Bundle();
            out.putString("catalog", Base64.encodeToString(bytes, Base64.NO_WRAP));
            return out;
        } catch (org.json.JSONException e) {
            throw new IllegalStateException("Invalid directory", e);
        } finally {
            Binder.restoreCallingIdentity(caller);
        }
    }

    @Override public Cursor query(Uri u, String[] p, String s, String[] a, String o) { throw new UnsupportedOperationException(); }
    @Override public String getType(Uri u) { return null; }
    @Override public Uri insert(Uri u, ContentValues v) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri u, String s, String[] a) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri u, ContentValues v, String s, String[] a) { throw new UnsupportedOperationException(); }
}
