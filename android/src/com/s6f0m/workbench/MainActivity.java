package com.s6f0m.workbench;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.SharedPreferences;
import android.hardware.usb.UsbConstants;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbDeviceConnection;
import android.hardware.usb.UsbEndpoint;
import android.hardware.usb.UsbInterface;
import android.hardware.usb.UsbManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.OpenableColumns;
import android.view.View;
import android.webkit.JavascriptInterface;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;

public class MainActivity extends Activity {
    static {
        System.loadLibrary("s6f0m_android");
    }

    // Rust core (crates/s6f0m-android).
    public static native String nativeRun(String content, String name, String fogsDir);
    public static native byte[] nativeBuildUf2(String content, String name, String fogsDir);
    public static native String nativeLastError();
    public static native String nativeConvert(String path, String name);

    private static final String ACTION_USB_PERMISSION = "com.s6f0m.workbench.USB_PERMISSION";
    private static final int REQ_OPEN = 1001;
    private static final int REQ_SAVE = 1002;
    private static final int REQ_LOGS = 1003;
    private static final int REQ_BUILD = 1004;
    private static final int REQ_CONVERT = 1005;

    private WebView webView;
    private UsbManager usbManager;
    private SharedPreferences prefs;
    private CdcPort cdcPort;
    private volatile Pending pendingAction;

    private static class Pending {
        int id;
        String cmd;
        JSONObject data;
        byte[] bytes;
        String name;
    }

    private File fogsDir() {
        File dir = new File(getFilesDir(), "fogs");
        if (!dir.exists()) dir.mkdirs();
        return dir;
    }

    private File lastFile() {
        return new File(getFilesDir(), "last.mfbs");
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        usbManager = (UsbManager) getSystemService(Context.USB_SERVICE);
        prefs = getSharedPreferences("s6f0m", MODE_PRIVATE);

        webView = new WebView(this);
        webView.setBackgroundColor(0xFF090A0C);
        webView.setFitsSystemWindows(true);
        WebSettings ws = webView.getSettings();
        ws.setJavaScriptEnabled(true);
        ws.setDomStorageEnabled(true);
        ws.setAllowFileAccess(true);
        ws.setAllowContentAccess(true);
        ws.setMediaPlaybackRequiresUserGesture(false);
        ws.setTextZoom(100);
        webView.setWebViewClient(new WebViewClient());
        webView.addJavascriptInterface(new Bridge(), "S6Host");
        setContentView(webView);
        webView.loadUrl("file:///android_asset/index.html");
    }

    @Override
    public void onBackPressed() {
        super.onBackPressed();
    }

    @Override
    protected void onDestroy() {
        if (cdcPort != null) {
            cdcPort.close();
            cdcPort = null;
        }
        if (webView != null) {
            webView.destroy();
        }
        super.onDestroy();
    }

    // ------------------------------------------------------------------ bridge
    private class Bridge {
        @JavascriptInterface
        public void postMessage(String raw) {
            int id = 0;
            try {
                JSONObject req = new JSONObject(raw);
                id = req.optInt("id", 0);
                String cmd = req.optString("cmd", "");
                JSONObject data = req.optJSONObject("data");
                if (data == null) data = new JSONObject();
                handle(id, cmd, data);
            } catch (Throwable t) {
                JSONObject err = new JSONObject();
                try { err.put("__error", String.valueOf(t.getMessage())); } catch (Exception ignored) {}
                reply(id, err);
            }
        }
    }

    private void reply(int id, JSONObject obj) {
        final String js = "window.__hostReply(" + id + "," + obj.toString() + ");";
        runOnUiThread(() -> {
            if (webView != null) webView.evaluateJavascript(js, null);
        });
    }

    private static JSONObject errorObj(String message) {
        JSONObject o = new JSONObject();
        try { o.put("error", message == null ? "unknown error" : message); } catch (Exception ignored) {}
        return o;
    }

    private String readAsset(String name) {
        try (InputStream in = getAssets().open(name)) {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buf = new byte[4096];
            int n;
            while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
            return out.toString("UTF-8");
        } catch (Exception e) {
            return "";
        }
    }

    private void handle(int id, String cmd, JSONObject data) throws Exception {
        switch (cmd) {
            case "boot": cmdBoot(id); break;
            case "autosave": cmdAutosave(id, data); break;
            case "open": showOpenPicker(id); break;
            case "save": cmdSave(id, data); break;
            case "save_logs": cmdSaveLogsInternal(id, data); break;
            case "convert": showConvertPicker(id); break;
            case "save_fog": cmdSaveFog(id, data); break;
            case "build": cmdBuild(id, data); break;
            case "run": cmdRun(id, data); break;
            case "list_boards": reply(id, listBoards()); break;
            case "serial_connect": cmdSerialConnect(id, data); break;
            case "serial_poll": cmdSerialPoll(id); break;
            case "serial_write": cmdSerialWrite(id, data); break;
            case "serial_disconnect": cmdSerialDisconnect(id); break;
            case "wipe": cmdWipe(id, data); break;
            case "bootsel_flash": reply(id, errorObj("Android cannot mount the RPI-RP2 drive. After a wipe, copy a UF2 to RPI-RP2 from a computer.")); break;
            default: reply(id, errorObj("unknown host command '" + cmd + "'")); break;
        }
    }

    private static String textName(JSONObject data, String fallback) {
        String n = data.optString("name", fallback);
        return (n == null || n.trim().isEmpty()) ? fallback : n;
    }

    private static String withMfbs(String name) {
        String n = name == null ? "untitled" : name.trim();
        if (n.isEmpty()) n = "untitled";
        if (n.toLowerCase().endsWith(".mfbs")) return n;
        int dot = n.lastIndexOf('.');
        if (dot > 0) n = n.substring(0, dot);
        return n + ".mfbs";
    }

    private String displayName(Uri uri) {
        try (android.database.Cursor c = getContentResolver().query(uri, null, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                int idx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                if (idx >= 0) {
                    String s = c.getString(idx);
                    if (s != null && !s.isEmpty()) return s;
                }
            }
        } catch (Exception ignored) {}
        String p = uri.getLastPathSegment();
        return p == null ? "file" : p;
    }

    private String readUri(Uri uri) throws Exception {
        try (InputStream in = getContentResolver().openInputStream(uri)) {
            if (in == null) throw new Exception("cannot open input stream");
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buf = new byte[8192];
            int n;
            while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
            return out.toString("UTF-8");
        }
    }

    private void writeUri(Uri uri, byte[] bytes) throws Exception {
        OutputStream out;
        try {
            out = getContentResolver().openOutputStream(uri, "wt");
        } catch (Exception e) {
            out = getContentResolver().openOutputStream(uri, "w");
        }
        if (out == null) throw new Exception("cannot open output stream");
        try (OutputStream o = out) {
            o.write(bytes);
            o.flush();
        }
    }

    // ------------------------------------------------------------------ files
    private void cmdBoot(int id) throws Exception {
        JSONObject o = new JSONObject();
        String name = prefs.getString("name", "rgb.mfbs");
        String path = prefs.getString("path", "");
        String content = "";
        if (lastFile().exists()) {
            content = readUri(Uri.fromFile(lastFile()));
        }
        if (content.isEmpty()) {
            content = readAsset("default.s6");
            if (content.isEmpty()) content = "State {\n  yell(\"S6F0M\")\n}\nPool { rest(1000) }\n";
        }
        JSONArray fogs = new JSONArray();
        File[] files = fogsDir().listFiles();
        if (files != null) {
            for (File f : files) {
                String fn = f.getName();
                if (fn.toLowerCase().endsWith(".fog")) fogs.put(fn.substring(0, fn.length() - 4));
            }
        }
        o.put("content", content);
        o.put("name", name);
        o.put("path", path.isEmpty() ? JSONObject.NULL : path);
        o.put("version", "0.1.0");
        o.put("fogs", fogs);
        reply(id, o);
    }

    private void cmdAutosave(int id, JSONObject data) throws Exception {
        String content = data.optString("content", "");
        String name = data.optString("name", prefs.getString("name", "rgb.mfbs"));
        if (name.trim().isEmpty()) name = "rgb.mfbs";
        writeUri(Uri.fromFile(lastFile()), content.getBytes(StandardCharsets.UTF_8));
        prefs.edit().putString("name", name).apply();
        JSONObject o = new JSONObject();
        o.put("ok", true);
        reply(id, o);
    }

    private void cmdSave(int id, JSONObject data) throws Exception {
        String content = data.optString("content", "");
        String name = data.optString("name", prefs.getString("name", "rgb.mfbs"));
        boolean saveAs = data.optBoolean("saveAs", false);
        String path = prefs.getString("path", "");
        if (!saveAs && path.startsWith("content://")) {
            Uri uri = Uri.parse(path);
            try {
                writeUri(uri, content.getBytes(StandardCharsets.UTF_8));
            } catch (Exception e) {
                // The document may have been deleted; fall back to Save As.
                openSavePicker(id, name, content);
                return;
            }
            writeUri(Uri.fromFile(lastFile()), content.getBytes(StandardCharsets.UTF_8));
            String currentName = prefs.getString("name", withMfbs(name));
            prefs.edit().putString("name", currentName).apply();
            JSONObject o = new JSONObject();
            o.put("path", path);
            o.put("name", currentName);
            reply(id, o);
            return;
        }
        openSavePicker(id, name, content);
    }

    private void openSavePicker(int id, String name, String content) {
        Pending p = new Pending();
        p.id = id; p.cmd = "save"; p.name = withMfbs(name);
        try { p.data = new JSONObject().put("content", content); } catch (Exception ignored) {}
        pendingAction = p;
        Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType("application/octet-stream");
        intent.putExtra(Intent.EXTRA_TITLE, p.name);
        startActivityForResultUi(intent, REQ_SAVE);
    }

    private void showOpenPicker(int id) {
        Pending p = new Pending();
        p.id = id; p.cmd = "open";
        pendingAction = p;
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType("*/*");
        startActivityForResultUi(intent, REQ_OPEN);
    }

    private void showConvertPicker(int id) {
        Pending p = new Pending();
        p.id = id; p.cmd = "convert";
        pendingAction = p;
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType("*/*");
        startActivityForResultUi(intent, REQ_CONVERT);
    }

    private void showCreatePicker(int id, String cmd, String name, String mime, byte[] bytes, JSONObject extra) {
        Pending p = new Pending();
        p.id = id; p.cmd = cmd; p.name = name; p.bytes = bytes; p.data = extra;
        pendingAction = p;
        Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType(mime);
        intent.putExtra(Intent.EXTRA_TITLE, name);
        int code = "save_logs".equals(cmd) ? REQ_LOGS : REQ_BUILD;
        startActivityForResultUi(intent, code);
    }

    private void startActivityForResultUi(Intent intent, int code) {
        runOnUiThread(() -> {
            try {
                startActivityForResult(intent, code);
            } catch (Exception e) {
                Pending p = pendingAction;
                pendingAction = null;
                if (p != null) reply(p.id, errorObj("cannot open file picker: " + e.getMessage()));
            }
        });
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        Pending p = pendingAction;
        pendingAction = null;
        if (p == null) return;
        if (resultCode != RESULT_OK || data == null || data.getData() == null) {
            JSONObject o = new JSONObject();
            try { o.put("canceled", true); } catch (Exception ignored) {}
            reply(p.id, o);
            return;
        }
        Uri uri = data.getData();
        try {
            if (requestCode == REQ_OPEN) {
                String content = readUri(uri);
                String name = withMfbs(displayName(uri));
                try {
                    getContentResolver().takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
                } catch (Exception ignored) {}
                prefs.edit().putString("name", name).putString("path", uri.toString()).apply();
                writeUri(Uri.fromFile(lastFile()), content.getBytes(StandardCharsets.UTF_8));
                JSONObject o = new JSONObject();
                o.put("content", content);
                o.put("name", name);
                o.put("path", uri.toString());
                reply(p.id, o);
            } else if (requestCode == REQ_SAVE) {
                String content = p.data != null ? p.data.optString("content", "") : "";
                writeUri(uri, content.getBytes(StandardCharsets.UTF_8));
                String name = withMfbs(displayName(uri));
                prefs.edit().putString("name", name).putString("path", uri.toString()).apply();
                writeUri(Uri.fromFile(lastFile()), content.getBytes(StandardCharsets.UTF_8));
                JSONObject o = new JSONObject();
                o.put("path", uri.toString());
                o.put("name", name);
                reply(p.id, o);
            } else if (requestCode == REQ_LOGS) {
                String content = "";
                // The log text is passed through the pending data by cmdSaveLogs.
                if (p.data != null) content = p.data.optString("content", "");
                writeUri(uri, content.getBytes(StandardCharsets.UTF_8));
                JSONObject o = new JSONObject();
                o.put("path", uri.toString());
                reply(p.id, o);
            } else if (requestCode == REQ_BUILD) {
                writeUri(uri, p.bytes == null ? new byte[0] : p.bytes);
                JSONObject o = new JSONObject();
                o.put("path", uri.toString());
                o.put("bytes", p.bytes == null ? 0 : p.bytes.length);
                o.put("blocks", (p.bytes == null ? 0 : p.bytes.length) / 512);
                reply(p.id, o);
            } else if (requestCode == REQ_CONVERT) {
                String dn = displayName(uri);
                String safe = dn.replaceAll("[^A-Za-z0-9._-]", "_");
                File cache = new File(getCacheDir(), "convert_" + safe);
                byte[] inBytes;
                try (InputStream in = getContentResolver().openInputStream(uri)) {
                    if (in == null) throw new Exception("cannot open input stream");
                    ByteArrayOutputStream out = new ByteArrayOutputStream();
                    byte[] buf = new byte[8192]; int n;
                    while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
                    inBytes = out.toByteArray();
                }
                try (FileOutputStream fo = new FileOutputStream(cache)) { fo.write(inBytes); }
                String stem = safe;
                int dot = stem.lastIndexOf('.');
                if (dot > 0) stem = stem.substring(0, dot);
                String res = nativeConvert(cache.getAbsolutePath(), stem);
                cache.delete();
                JSONObject o = new JSONObject(res);
                reply(p.id, o);
            }
        } catch (Exception e) {
            reply(p.id, errorObj(e.getMessage()));
        }
    }

    private void cmdSaveLogsInternal(int id, JSONObject data) {
        String content = data.optString("content", "");
        String name = textName(data, "s6f0m.log");
        JSONObject extra = new JSONObject();
        try { extra.put("content", content); } catch (Exception ignored) {}
        showCreatePicker(id, "save_logs", name, "text/plain", null, extra);
    }

    private void cmdSaveFog(int id, JSONObject data) {
        String name = data.optString("name", "");
        String source = data.optString("source", "");
        if (name.isEmpty() || !name.matches("[A-Za-z0-9_]+")) {
            reply(id, errorObj("Fog name must be one word (letters, digits, underscore)"));
            return;
        }
        File out = new File(fogsDir(), name + ".fog");
        try (FileOutputStream fo = new FileOutputStream(out)) {
            fo.write(source.getBytes(StandardCharsets.UTF_8));
            JSONObject o = new JSONObject();
            o.put("path", out.getAbsolutePath());
            reply(id, o);
        } catch (Exception e) {
            reply(id, errorObj("cannot save Fog: " + e.getMessage()));
        }
    }

    // ------------------------------------------------------------------ native build/run
    private void cmdRun(int id, JSONObject data) {
        String content = data.optString("content", "");
        String name = data.optString("name", prefs.getString("name", "rgb.mfbs"));
        try {
            String res = nativeRun(content, name, fogsDir().getAbsolutePath());
            reply(id, new JSONObject(res));
        } catch (Throwable t) {
            reply(id, errorObj("native run failed: " + t.getMessage()));
        }
    }

    private void cmdBuild(int id, JSONObject data) {
        String content = data.optString("content", "");
        String name = data.optString("name", prefs.getString("name", "rgb.mfbs"));
        byte[] uf2;
        try {
            uf2 = nativeBuildUf2(content, name, fogsDir().getAbsolutePath());
        } catch (Throwable t) {
            reply(id, errorObj("native build failed: " + t.getMessage()));
            return;
        }
        if (uf2 == null) {
            String err = nativeLastError();
            try {
                JSONObject o = new JSONObject(err);
                reply(id, o);
            } catch (Exception e) {
                reply(id, errorObj(err == null || err.isEmpty() ? "build failed" : err));
            }
            return;
        }
        String stem = name;
        int dot = stem.lastIndexOf('.');
        if (dot > 0) stem = stem.substring(0, dot);
        showCreatePicker(id, "build", stem + ".uf2", "application/octet-stream", uf2, null);
    }

    // ------------------------------------------------------------------ USB devices
    private JSONObject listBoards() {
        JSONArray xiao = new JSONArray();
        JSONArray all = new JSONArray();
        try {
            for (UsbDevice d : usbManager.getDeviceList().values()) {
                int vid = d.getVendorId();
                int pid = d.getProductId();
                String name = d.getProductName() == null ? "USB device" : d.getProductName();
                String manufacturer = d.getManufacturerName() == null ? "" : d.getManufacturerName();
                boolean isBoot = (vid == 0x2e8a && pid == 0x0003);
                boolean hasCdc = hasCdcInterface(d);
                boolean isXiao = vid == 0x2e8a || vid == 0x2886
                        || (name + " " + manufacturer).toLowerCase().contains("xiao")
                        || (name + " " + manufacturer).toLowerCase().contains("rp2040")
                        || (name + " " + manufacturer).toLowerCase().contains("seeed");
                String kind = isBoot ? "bootsel" : (hasCdc ? "cdc" : "usb");
                JSONObject o = new JSONObject();
                o.put("name", isBoot ? "RPI-RP2 BOOTSEL" : name);
                o.put("path", (isBoot || hasCdc) ? "usb:" + d.getDeviceId() : JSONObject.NULL);
                o.put("vid", String.format("0x%04x", vid));
                o.put("pid", String.format("0x%04x", pid));
                o.put("product", name);
                o.put("manufacturer", manufacturer);
                o.put("xiao", isXiao);
                o.put("kind", kind);
                all.put(o);
                if (isXiao) xiao.put(o);
            }
        } catch (Exception ignored) {}
        JSONObject out = new JSONObject();
        try {
            out.put("xiao", xiao);
            out.put("all", all);
        } catch (Exception ignored) {}
        return out;
    }

    private static boolean hasCdcInterface(UsbDevice d) {
        for (int i = 0; i < d.getInterfaceCount(); i++) {
            UsbInterface intf = d.getInterface(i);
            if (intf.getInterfaceClass() == UsbConstants.USB_CLASS_CDC_DATA || intf.getInterfaceClass() == UsbConstants.USB_CLASS_COMM) {
                return true;
            }
        }
        return false;
    }

    private UsbDevice findDevice(String path) {
        if (path == null || !path.startsWith("usb:")) return null;
        int id;
        try { id = Integer.parseInt(path.substring(4)); } catch (Exception e) { return null; }
        for (UsbDevice d : usbManager.getDeviceList().values()) {
            if (d.getDeviceId() == id) return d;
        }
        return null;
    }

    private UsbDevice findBootselDevice() {
        for (UsbDevice d : usbManager.getDeviceList().values()) {
            if (d.getVendorId() == 0x2e8a && d.getProductId() == 0x0003) return d;
        }
        return null;
    }

    private boolean ensurePermission(UsbDevice dev) {
        if (usbManager.hasPermission(dev)) return true;
        final CountDownLatch latch = new CountDownLatch(1);
        final AtomicBoolean granted = new AtomicBoolean(false);
        BroadcastReceiver receiver = new BroadcastReceiver() {
            @Override public void onReceive(Context context, Intent intent) {
                UsbDevice extra = intent.getParcelableExtra(UsbManager.EXTRA_DEVICE);
                if (extra != null && extra.getDeviceId() == dev.getDeviceId()) {
                    granted.set(intent.getBooleanExtra(UsbManager.EXTRA_PERMISSION_GRANTED, false));
                    latch.countDown();
                }
            }
        };
        IntentFilter filter = new IntentFilter(ACTION_USB_PERMISSION);
        try {
            if (Build.VERSION.SDK_INT >= 33) registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED);
            else registerReceiver(receiver, filter);
        } catch (Exception e) {
            return false;
        }
        PendingIntent pi = PendingIntent.getBroadcast(this, 0,
                new Intent(ACTION_USB_PERMISSION).setPackage(getPackageName()),
                PendingIntent.FLAG_MUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        runOnUiThread(() -> {
            try { usbManager.requestPermission(dev, pi); }
            catch (Exception e) { latch.countDown(); }
        });
        boolean ok = false;
        try { ok = latch.await(30, TimeUnit.SECONDS); } catch (InterruptedException ignored) {}
        try { unregisterReceiver(receiver); } catch (Exception ignored) {}
        return ok && granted.get();
    }

    // ------------------------------------------------------------------ USB CDC serial
    private static class CdcPort {
        UsbDeviceConnection conn;
        UsbEndpoint inEp, outEp;
        UsbInterface commIntf, dataIntf;
        byte[] acc = new byte[0];
        byte[] readBuf = new byte[4096];
        int errorCount = 0;

        static CdcPort open(UsbManager mgr, UsbDevice dev) {
            UsbDeviceConnection c = mgr.openDevice(dev);
            if (c == null) return null;
            CdcPort p = new CdcPort();
            p.conn = c;
            for (int i = 0; i < dev.getInterfaceCount(); i++) {
                UsbInterface intf = dev.getInterface(i);
                if (intf.getInterfaceClass() == UsbConstants.USB_CLASS_COMM) p.commIntf = intf;
                if (intf.getInterfaceClass() == UsbConstants.USB_CLASS_CDC_DATA) p.dataIntf = intf;
            }
            if (p.dataIntf == null) {
                for (int i = 0; i < dev.getInterfaceCount(); i++) {
                    UsbInterface intf = dev.getInterface(i);
                    if (findBulkEndpoints(intf, p)) { p.dataIntf = intf; break; }
                }
            }
            if (p.dataIntf == null) { c.close(); return null; }
            if (p.inEp == null || p.outEp == null) {
                if (!findBulkEndpoints(p.dataIntf, p)) { c.close(); return null; }
            }
            if (p.commIntf != null) c.claimInterface(p.commIntf, true);
            c.claimInterface(p.dataIntf, true);
            int ctrlIntf = p.commIntf != null ? p.commIntf.getId() : p.dataIntf.getId();
            // Line coding: 115200 8N1.
            byte[] lineCoding = new byte[] { 0x00, (byte) 0xC2, 0x01, 0x00, 0, 0, 8 };
            c.controlTransfer(0x21, 0x20, 0, ctrlIntf, lineCoding, 7, 200);
            c.controlTransfer(0x21, 0x22, 0x03, ctrlIntf, null, 0, 200);
            return p;
        }

        static boolean findBulkEndpoints(UsbInterface intf, CdcPort p) {
            UsbEndpoint in = null, out = null;
            for (int e = 0; e < intf.getEndpointCount(); e++) {
                UsbEndpoint ep = intf.getEndpoint(e);
                if (ep.getType() != UsbConstants.USB_ENDPOINT_XFER_BULK) continue;
                if (ep.getDirection() == UsbConstants.USB_DIR_IN) in = ep; else out = ep;
            }
            if (in != null && out != null) { p.inEp = in; p.outEp = out; return true; }
            return false;
        }

        synchronized boolean write(byte[] data) {
            if (conn == null || outEp == null) return false;
            int off = 0;
            while (off < data.length) {
                int chunk = Math.min(data.length - off, 4096);
                byte[] part = new byte[chunk];
                System.arraycopy(data, off, part, 0, chunk);
                int n = conn.bulkTransfer(outEp, part, chunk, 800);
                if (n <= 0) return false;
                off += n;
            }
            return true;
        }

        synchronized List<String> pollLines() {
            List<String> lines = new ArrayList<>();
            if (conn == null || inEp == null) return lines;
            int n = conn.bulkTransfer(inEp, readBuf, readBuf.length, 15);
            if (n < 0) {
                errorCount++;
                if (errorCount > 4) { close(); }
                return lines;
            }
            errorCount = 0;
            if (n > 0) {
                byte[] next = new byte[acc.length + n];
                System.arraycopy(acc, 0, next, 0, acc.length);
                System.arraycopy(readBuf, 0, next, acc.length, n);
                acc = next;
            }
            int start = 0;
            int i = 0;
            while (i < acc.length) {
                if (acc[i] == '\n' || acc[i] == '\r') {
                    if (i > start) lines.add(new String(acc, start, i - start, StandardCharsets.UTF_8));
                    if (acc[i] == '\r' && i + 1 < acc.length && acc[i + 1] == '\n') i++;
                    start = i + 1;
                }
                i++;
            }
            if (start > 0) {
                byte[] rest = new byte[acc.length - start];
                System.arraycopy(acc, start, rest, 0, rest.length);
                acc = rest;
            }
            if (acc.length > 4096) {
                lines.add(new String(acc, StandardCharsets.UTF_8));
                acc = new byte[0];
            }
            return lines;
        }

        synchronized void close() {
            if (conn != null) {
                try { if (commIntf != null) conn.releaseInterface(commIntf); } catch (Exception ignored) {}
                try { if (dataIntf != null) conn.releaseInterface(dataIntf); } catch (Exception ignored) {}
                try { conn.close(); } catch (Exception ignored) {}
            }
            conn = null;
        }
    }

    private void cmdSerialConnect(int id, JSONObject data) {
        String path = data.optString("path", "");
        UsbDevice dev = findDevice(path);
        if (dev == null) { reply(id, errorObj("USB device is no longer connected")); return; }
        if (!ensurePermission(dev)) { reply(id, errorObj("USB permission was not granted")); return; }
        if (cdcPort != null) { cdcPort.close(); cdcPort = null; }
        CdcPort p = CdcPort.open(usbManager, dev);
        if (p == null) { reply(id, errorObj("This USB device has no CDC serial interface")); return; }
        cdcPort = p;
        JSONObject o = new JSONObject();
        try { o.put("ok", true); o.put("path", path); o.put("baud", 115200); } catch (Exception ignored) {}
        reply(id, o);
    }

    private void cmdSerialPoll(int id) {
        JSONObject o = new JSONObject();
        try {
            CdcPort p = cdcPort;
            boolean connected = p != null && p.conn != null;
            JSONArray lines = new JSONArray();
            if (p != null) {
                for (String line : p.pollLines()) lines.put(line);
                connected = p.conn != null;
            }
            o.put("connected", connected);
            o.put("lines", lines);
        } catch (Exception e) {
            try { o.put("connected", false); o.put("lines", new JSONArray()); } catch (Exception ignored) {}
        }
        reply(id, o);
    }

    private void cmdSerialWrite(int id, JSONObject data) {
        CdcPort p = cdcPort;
        JSONObject o = new JSONObject();
        try {
            if (p == null) { o.put("ok", false); o.put("error", "serial port is not connected"); }
            else {
                boolean ok = p.write(data.optString("data", "").getBytes(StandardCharsets.UTF_8));
                o.put("ok", ok);
                if (!ok) o.put("error", "USB serial write failed");
            }
        } catch (Exception e) {
            try { o.put("ok", false); o.put("error", String.valueOf(e.getMessage())); } catch (Exception ignored) {}
        }
        reply(id, o);
    }

    private void cmdSerialDisconnect(int id) {
        CdcPort p = cdcPort; cdcPort = null;
        if (p != null) p.close();
        JSONObject o = new JSONObject();
        try { o.put("ok", true); } catch (Exception ignored) {}
        reply(id, o);
    }

    // ------------------------------------------------------------------ Wipe / PICOBOOT
    private void cmdWipe(int id, JSONObject data) {
        final String path = data.optString("path", "");
        new Thread(() -> {
            JSONObject out = new JSONObject();
            try {
                UsbDevice dev = path.isEmpty() ? null : findDevice(path);
                UsbDevice boot = null;
                if (dev != null && dev.getVendorId() == 0x2e8a && dev.getProductId() == 0x0003) {
                    boot = dev;
                } else if (dev != null) {
                    // 1200-baud touch on CDC ACM: SET_LINE_CODING 1200 8N1, pulse DTR, close.
                    if (!ensurePermission(dev)) { out.put("ok", false); out.put("message", "USB permission was not granted."); reply(id, out); return; }
                    if (cdcPort != null) { cdcPort.close(); cdcPort = null; }
                    UsbDeviceConnection c = usbManager.openDevice(dev);
                    if (c != null) {
                        UsbInterface comm = null;
                        for (int i = 0; i < dev.getInterfaceCount(); i++) {
                            if (dev.getInterface(i).getInterfaceClass() == UsbConstants.USB_CLASS_COMM) { comm = dev.getInterface(i); break; }
                        }
                        int intfId = comm != null ? comm.getId() : 0;
                        if (comm != null) c.claimInterface(comm, true);
                        byte[] coding = new byte[] { (byte) 0xB0, 0x04, 0x00, 0x00, 0, 0, 8 };
                        c.controlTransfer(0x21, 0x20, 0, intfId, coding, 7, 300);
                        c.controlTransfer(0x21, 0x22, 0x01, intfId, null, 0, 300);
                        try { Thread.sleep(120); } catch (InterruptedException ignored) {}
                        c.controlTransfer(0x21, 0x22, 0x00, intfId, null, 0, 300);
                        try { if (comm != null) c.releaseInterface(comm); } catch (Exception ignored) {}
                        c.close();
                    }
                    for (int i = 0; i < 20 && boot == null; i++) {
                        try { Thread.sleep(250); } catch (InterruptedException ignored) {}
                        boot = findBootselDevice();
                    }
                } else {
                    boot = findBootselDevice();
                }
                if (boot == null) {
                    out.put("ok", false);
                    out.put("message", "BOOTSEL device not found. Hold BOOT while plugging USB, then wipe again.");
                    reply(id, out);
                    return;
                }
                String err = picobootErase(boot);
                if (err == null) {
                    out.put("ok", true);
                    out.put("message", "Erase complete: 512 sectors (2 MB) cleared from 0x10000000. The board stays in BOOTSEL; copy a new .uf2 to RPI-RP2 from a computer to program it.");
                } else {
                    out.put("ok", false);
                    out.put("message", err);
                }
            } catch (Throwable t) {
                try { out.put("ok", false); out.put("message", "Wipe failed: " + t.getMessage()); } catch (Exception ignored) {}
            }
            reply(id, out);
        }, "s6f0m-wipe").start();
    }

    /** Returns null on success, or an error message. */
    private String picobootErase(UsbDevice dev) {
        if (!ensurePermission(dev)) return "USB permission for the BOOTSEL device was not granted.";
        UsbDeviceConnection conn = usbManager.openDevice(dev);
        if (conn == null) return "Cannot open the BOOTSEL USB device.";
        try {
            UsbInterface target = null;
            for (int i = 0; i < dev.getInterfaceCount(); i++) {
                UsbInterface intf = dev.getInterface(i);
                if (intf.getInterfaceClass() == 0xFF && intf.getInterfaceSubclass() == 0 && intf.getInterfaceProtocol() == 0) {
                    target = intf; break;
                }
            }
            if (target == null) {
                for (int i = 0; i < dev.getInterfaceCount(); i++) {
                    UsbInterface intf = dev.getInterface(i);
                    if (intf.getInterfaceClass() == 0xFF) { target = intf; break; }
                }
            }
            if (target == null) return "PICOBOOT interface not found on the BOOTSEL device.";
            if (!conn.claimInterface(target, true)) return "Cannot claim the PICOBOOT interface.";
            UsbEndpoint inEp = null, outEp = null;
            for (int e = 0; e < target.getEndpointCount(); e++) {
                UsbEndpoint ep = target.getEndpoint(e);
                if (ep.getType() != UsbConstants.USB_ENDPOINT_XFER_BULK) continue;
                if (ep.getDirection() == UsbConstants.USB_DIR_IN) inEp = ep; else outEp = ep;
            }
            if (inEp == null || outEp == null) return "PICOBOOT bulk endpoints not found.";
            // Reset the PICOBOOT state machine.
            conn.controlTransfer(0x41, 0x41, 0, 0, null, 0, 1000);
            int[] token = { 1 };
            String err;
            err = picobootCommand(conn, inEp, outEp, token, 1, new long[] { 1 }, 0);
            if (err != null) return "PICOBOOT exclusive access failed: " + err;
            for (int sector = 0; sector < 512; sector++) {
                err = picobootCommand(conn, inEp, outEp, token, 3, new long[] { 0x10000000L + (long) sector * 4096L, 4096L }, 0);
                if (err != null) return "Flash erase failed at sector " + sector + ": " + err;
            }
            return null;
        } finally {
            try { conn.close(); } catch (Exception ignored) {}
        }
    }

    private String picobootCommand(UsbDeviceConnection conn, UsbEndpoint inEp, UsbEndpoint outEp, int[] token, int cmdId, long[] args, int transferLen) {
        try {
            ByteBuffer bb = ByteBuffer.allocate(32).order(ByteOrder.LITTLE_ENDIAN);
            bb.putInt(0x431fd10b);
            bb.putInt(token[0]++);
            bb.put((byte) cmdId);
            bb.put((byte) (args.length * 4));
            bb.putShort((short) 0);
            bb.putInt(transferLen);
            for (int i = 0; i < 4; i++) bb.putInt(i < args.length ? (int) args[i] : 0);
            byte[] cmd = bb.array();
            int sent = conn.bulkTransfer(outEp, cmd, cmd.length, 3000);
            if (sent != cmd.length) return "command write returned " + sent;
            byte[] ack = new byte[1];
            int got = 0;
            for (int tries = 0; tries < 3 && got <= 0; tries++) {
                got = conn.bulkTransfer(inEp, ack, 1, 3000);
            }
            if (got <= 0) return "no PICOBOOT acknowledgement";
            return null;
        } catch (Exception e) {
            return String.valueOf(e.getMessage());
        }
    }
}
