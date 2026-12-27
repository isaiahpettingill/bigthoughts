package app.bigthoughts;

import android.app.NativeActivity;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.provider.OpenableColumns;
import java.io.*;
import java.nio.charset.StandardCharsets;

/** SAF grants are used for a single import/export. No broad storage permission. */
public final class MapActivity extends NativeActivity {
    static { System.loadLibrary("bigthoughts"); }
    private static native void safeArea(int left, int top, int right, int bottom);

    @Override protected void onCreate(android.os.Bundle state) {
        super.onCreate(state);
        // NativeActivity draws into the window surface, not a padded View.
        // Publish physical insets whenever bars, keyboard or cutouts change.
        android.view.Window window = getWindow();
        android.view.View decor = window.getDecorView();
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false);
        } else {
            decor.setSystemUiVisibility(android.view.View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                | android.view.View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                | android.view.View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }
        decor.setOnApplyWindowInsetsListener((view, insets) -> {
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                android.graphics.Insets area = insets.getInsets(android.view.WindowInsets.Type.systemBars()
                    | android.view.WindowInsets.Type.displayCutout() | android.view.WindowInsets.Type.ime());
                safeArea(area.left, area.top, area.right, area.bottom);
            } else {
                android.view.DisplayCutout cut = insets.getDisplayCutout();
                safeArea(Math.max(insets.getSystemWindowInsetLeft(), cut == null ? 0 : cut.getSafeInsetLeft()),
                    Math.max(insets.getSystemWindowInsetTop(), cut == null ? 0 : cut.getSafeInsetTop()),
                    Math.max(insets.getSystemWindowInsetRight(), cut == null ? 0 : cut.getSafeInsetRight()),
                    Math.max(insets.getSystemWindowInsetBottom(), cut == null ? 0 : cut.getSafeInsetBottom()));
            }
            view.postInvalidateOnAnimation();
            return view.onApplyWindowInsets(insets);
        });
        decor.requestApplyInsets();
        if (state == null && (getIntent().getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0)
            shares.receive(getIntent());
    }

    // One dialog owns both input connections. Neither an IME resize nor a
    // switch to another app should rebuild the fields or clear their values.
    private android.app.AlertDialog clientDialog;
    private volatile byte[] clientResult;

    // Called by the render thread. Only explicit form actions return data.
    public byte[] driveClient(String request) {
        if (!request.isEmpty()) {
            clientResult = null;
            runOnUiThread(() -> {
                try {
                    if (isFinishing() || isDestroyed()) { finishClient("cancel", "", ""); return; }
                    showClient(new org.json.JSONObject(request));
                } catch (org.json.JSONException | RuntimeException e) {
                    finishClient("error", "", "");
                }
            });
            return new byte[0];
        }
        byte[] result = clientResult;
        if (result == null) return new byte[0];
        clientResult = null;
        return result;
    }
    private void finishClient(String action, String id, String secret) {
        finishClient(action, id, secret, "");
    }
    private void finishClient(String action, String id, String secret, String url) {
        clientResult = new org.json.JSONArray().put(action).put(id).put(secret).put(url)
            .toString().getBytes(StandardCharsets.UTF_8);
    }
    private void showClient(org.json.JSONObject request) {
        android.widget.ScrollView scroll = new android.widget.ScrollView(this);
        android.widget.LinearLayout fields = new android.widget.LinearLayout(this);
        fields.setOrientation(android.widget.LinearLayout.VERTICAL);
        int pad = Math.round(20 * getResources().getDisplayMetrics().density);
        fields.setPadding(pad, pad / 2, pad, 0);
        scroll.addView(fields);
        boolean dav = request.optBoolean("webdav");
        android.widget.EditText url = new android.widget.EditText(this);
        android.widget.EditText id = new android.widget.EditText(this);
        android.widget.EditText secret = new android.widget.EditText(this);
        for (android.widget.EditText field : new android.widget.EditText[]{url, id, secret}) {
            if (!dav && field == url) continue;
            field.setSingleLine(true);
            field.setSaveEnabled(false);
            field.setImportantForAutofill(android.view.View.IMPORTANT_FOR_AUTOFILL_NO);
            field.setInputType(android.text.InputType.TYPE_CLASS_TEXT | (field == secret
                ? android.text.InputType.TYPE_TEXT_VARIATION_PASSWORD
                : field == url ? android.text.InputType.TYPE_TEXT_VARIATION_URI
                : android.text.InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS));
            field.setImeOptions(android.view.inputmethod.EditorInfo.IME_FLAG_NO_EXTRACT_UI
                | android.view.inputmethod.EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
                | (field == secret ? android.view.inputmethod.EditorInfo.IME_ACTION_DONE
                                   : android.view.inputmethod.EditorInfo.IME_ACTION_NEXT));
            if (dav) field.setHint(field == url ? "WebDAV folder URL" : field == id ? "Username" : "Password or app password");
            else field.setHint(field == id ? "Client ID" : "Client secret");
            fields.addView(field);
        }
        String saved = request.optString("saved");
        id.setText(request.optString("id"));
        secret.setText(request.optString("secret"));
        android.app.AlertDialog.Builder builder = new android.app.AlertDialog.Builder(this);
        if (dav) {
            url.setText(request.optString("url"));
        } else {
            if (!saved.isEmpty() && saved.equals(id.getText().toString())) secret.setHint("Client secret (saved)");
            android.widget.TextView redirect = new android.widget.TextView(this);
            redirect.setText("Redirect URI\nhttp://127.0.0.1:43782/");
            redirect.setTextIsSelectable(true);
            fields.addView(redirect);
            builder.setNeutralButton("Import JSON…", (d, which) -> finishClient("import", id.getText().toString(), secret.getText().toString()));
        }
        android.app.AlertDialog dialog = builder.setTitle(dav ? "WebDAV" : "Google Drive OAuth client").setView(scroll)
            .setNegativeButton("Cancel", (d, which) -> finishClient("cancel", "", ""))
            .setPositiveButton(dav ? "Connect" : "Save", null)
            .setOnCancelListener(d -> finishClient("cancel", "", "")).create();
        dialog.setCanceledOnTouchOutside(false);
        dialog.setOnDismissListener(d -> { if (clientDialog == d) clientDialog = null; });
        dialog.getWindow().addFlags(android.view.WindowManager.LayoutParams.FLAG_SECURE);
        dialog.getWindow().setSoftInputMode(android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE
            | android.view.WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE);
        String error = request.optString("error");
        if (!error.isEmpty()) dialog.setMessage(error);
        clientDialog = dialog;
        android.widget.EditText first = dav ? url : id;
        first.requestFocus();
        first.selectAll();
        dialog.show();
        dialog.getButton(android.content.DialogInterface.BUTTON_POSITIVE).setOnClickListener(v -> {
            String client = id.getText().toString().trim();
            if (dav) {
                String endpoint = url.getText().toString().trim();
                if (endpoint.isEmpty()) { url.setError("Enter the WebDAV folder URL"); url.requestFocus(); return; }
                if (client.isEmpty()) { id.setError("Enter the username"); id.requestFocus(); return; }
                finishClient("connect", client, secret.getText().toString(), endpoint);
                dialog.dismiss();
                return;
            }
            String key = secret.getText().toString().trim();
            if (!client.endsWith(".apps.googleusercontent.com")) {
                id.setError("Invalid Google client ID"); id.requestFocus(); return;
            }
            if (key.isEmpty() && !client.equals(saved)) {
                secret.setError("Enter the client secret"); secret.requestFocus(); return;
            }
            finishClient("save", client, key);
            dialog.dismiss();
        });
    }
    private final DriveAuthorization authorization = new DriveAuthorization(this);
    public byte[] driveToken(String email) { return authorization.token(email); }

    private final InlinePlayer player = new InlinePlayer();
    @Override protected void onStop() {
        player.stop();
        super.onStop();
    }
    @Override protected void onDestroy() {
        player.destroy();
        authorization.close();
        if (clientDialog != null) clientDialog.dismiss();
        super.onDestroy();
    }

    private File staging;
    private int operation;
    // Called on the Drive worker. The AES key never leaves Android Keystore.
    public byte[] driveCrypt(byte[] data, boolean seal) {
        try {
            String alias = "BigThoughts.Drive.v1";
            java.security.KeyStore store = java.security.KeyStore.getInstance("AndroidKeyStore");
            store.load(null);
            java.security.Key key = store.getKey(alias, null);
            if (key == null && seal) {
                javax.crypto.KeyGenerator gen = javax.crypto.KeyGenerator.getInstance("AES", "AndroidKeyStore");
                gen.init(new android.security.keystore.KeyGenParameterSpec.Builder(alias,
                    android.security.keystore.KeyProperties.PURPOSE_ENCRYPT | android.security.keystore.KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes("GCM").setEncryptionPaddings("NoPadding").setKeySize(256).build());
                key = gen.generateKey();
            }
            javax.crypto.Cipher cipher = javax.crypto.Cipher.getInstance("AES/GCM/NoPadding");
            if (seal) {
                cipher.init(javax.crypto.Cipher.ENCRYPT_MODE, key);
                byte[] iv = cipher.getIV();
                if (iv.length != 12) return new byte[0];
                byte[] body = cipher.doFinal(data);
                return java.nio.ByteBuffer.allocate(iv.length + body.length).put(iv).put(body).array();
            }
            cipher.init(javax.crypto.Cipher.DECRYPT_MODE, key, new javax.crypto.spec.GCMParameterSpec(128, data, 0, 12));
            return cipher.doFinal(data, 12, data.length - 12);
        } catch (Exception e) { return new byte[0]; }
    }
    public void openWeb(String link) {
        if (!link.startsWith("https://") && !link.startsWith("http://")) return;
        runOnUiThread(() -> {
            try { startActivity(new Intent(Intent.ACTION_VIEW, android.net.Uri.parse(link))); }
            catch (android.content.ActivityNotFoundException ignored) { }
        });
    }
    public void pickDocument(int op, String dir, String title) {
        runOnUiThread(() -> {
            staging = new File(dir);
            operation = op;
            if (op == 6) { new Thread(this::checkUpdate).start(); return; }
            if (op == 10) {
                new Thread(() -> transfer(Uri.parse(title))).start();
                return;
            }
            try {
                boolean writing = op == 2 || op == 7;
                Intent intent = new Intent(writing ? Intent.ACTION_CREATE_DOCUMENT : Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType(op == 2 ? "application/vnd.bigthoughts.map" : op == 7 ? exportMime(title) : op == 4 ? "image/*" : op == 5 ? "image/svg+xml" : "*/*");
                if (writing) intent.putExtra(Intent.EXTRA_TITLE, title);
                startActivityForResult(intent, 6182);
            } catch (RuntimeException e) { finishTransfer("error:" + e); }
        });
    }
    private static String exportMime(String title) {
        if (title.endsWith(".bts")) return "application/vnd.bigthoughts.map";
        if (title.endsWith(".itmz")) return "application/zip";
        if (title.endsWith(".typ")) return "text/plain";
        if (title.endsWith(".md")) return "text/markdown";
        if (title.endsWith(".opml")) return "text/x-opml";
        if (title.endsWith(".json")) return "application/json";
        if (title.endsWith(".svg")) return "image/svg+xml";
        if (title.endsWith(".png")) return "image/png";
        if (title.endsWith(".pdf")) return "application/pdf";
        return "text/html";
    }
    private void checkUpdate() {
        final String repo = "isaiahpettingill/bigthoughts";
        final String packageName = "BigThoughts-android-arm64.apk";
        try {
            java.net.URL api = new java.net.URL("https://api.github.com/repos/" + repo + "/releases/latest");
            javax.net.ssl.HttpsURLConnection c = (javax.net.ssl.HttpsURLConnection) api.openConnection();
            c.setRequestProperty("User-Agent", "BigThoughts-Android");
            c.setConnectTimeout(12000); c.setReadTimeout(12000);
            ByteArrayOutputStream data = new ByteArrayOutputStream();
            try (InputStream in = c.getInputStream()) { copy(in, data, 1024 * 1024); }
            finally { c.disconnect(); }
            org.json.JSONObject release = new org.json.JSONObject(data.toString("UTF-8"));
            String tag = release.getString("tag_name");
            if (!tag.matches("v?[0-9]+\\.[0-9]+\\.[0-9]+") || release.optBoolean("draft") || release.optBoolean("prerelease")) throw new IOException("No stable release");
            String[] current = getPackageManager().getPackageInfo(getPackageName(), 0).versionName.split("\\.");
            String[] latest = tag.replaceFirst("^v", "").split("\\.");
            int diff = 0;
            for (int i=0; i<3 && diff==0; i++) diff = Integer.compare(Integer.parseInt(latest[i]),Integer.parseInt(current[i]));
            if (diff <= 0) { finishTransfer("BigThoughts is up to date."); return; }
            org.json.JSONArray assets = release.getJSONArray("assets");
            for (int i=0; i<assets.length(); i++) {
                if (!packageName.equals(assets.getJSONObject(i).getString("name"))) continue;
                Uri url = Uri.parse("https://github.com/" + repo + "/releases/download/" + tag + "/" + packageName);
                runOnUiThread(() -> new android.app.AlertDialog.Builder(this).setTitle("BigThoughts " + tag)
                    .setNegativeButton("Later", (dialog, which) -> finishTransfer("cancel"))
                    .setOnCancelListener(dialog -> finishTransfer("cancel"))
                    .setPositiveButton("Download APK", (dialog, which) -> {
                        try { startActivity(new Intent(Intent.ACTION_VIEW, url)); finishTransfer("cancel"); }
                        catch (RuntimeException e) { finishTransfer("error:" + e); }
                    }).show());
                return;
            }
            throw new IOException("Missing Android package");
        } catch (Exception e) { finishTransfer("Update: " + e); }
    }
    private void finishTransfer(String message) {
        File tmp = new File(staging, "pending");
        try (FileOutputStream f = new FileOutputStream(tmp)) {
            f.write(message.getBytes(StandardCharsets.UTF_8));
        } catch (IOException e) { return; }
        tmp.renameTo(new File(staging, "result"));
    }
    private final Sharing shares = new Sharing(this);
    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        shares.receive(intent);
    }
    public byte[] exchange(String request) {
        if (request.equals("frame")) return player.poll();
        if (request.equals("stop")) { player.stop(); return new byte[0]; }
        if (request.startsWith("{\"play\":")) {
            try {
                org.json.JSONObject cmd = new org.json.JSONObject(request);
                player.play(cmd.getString("play"), cmd.getBoolean("video"));
            } catch (org.json.JSONException e) { player.stop(); }
            return new byte[0];
        }
        return shares.exchange(request);
    }
    String displayName(Uri uri) throws IOException {
        try (Cursor cursor = getContentResolver().query(uri, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                String name = cursor.getString(0);
                if (name != null && !name.isEmpty() && !name.contains("/") && !name.contains("\\") && !name.equals(".") && !name.equals("..")) return name;
            }
        }
        throw new IOException("Missing document name");
    }
    static void copy(InputStream in, OutputStream out, long limit) throws IOException {
        if (in == null || out == null) throw new IOException("Document provider unavailable");
        byte[] bytes = new byte[65536];
        for (int n; (n = in.read(bytes)) != -1;) {
            limit -= n;
            if (limit < 0) throw new IOException("File exceeds size limit");
            out.write(bytes, 0, n);
        }
    }
    @Override protected void onActivityResult(int code, int status, Intent data) {
        super.onActivityResult(code, status, data);
        if (authorization.onResult(code, status, data)) return;
        if (code != 6182 || staging == null) return;
        if (status != RESULT_OK || data == null || data.getData() == null) { finishTransfer("cancel"); return; }
        Uri uri = data.getData();
        new Thread(() -> transfer(uri)).start();
    }
    private void transfer(Uri uri) {
        try {
            String name = "";
            boolean openingMap = operation == 1 || operation == 10;
            if (operation == 2 || operation == 7) {
                try (InputStream in = new FileInputStream(new File(staging, operation == 2 ? "out.bigthoughts" : "export"));
                     OutputStream out = getContentResolver().openOutputStream(uri, "wt")) {
                    copy(in, out, Long.MAX_VALUE);
                }
            } else {
                name = displayName(uri);
                File input = new File(staging, "input");
                if (!input.mkdir()) throw new IOException("Cannot stage document");
                try (InputStream in = getContentResolver().openInputStream(uri);
                     OutputStream out = new FileOutputStream(new File(input, name))) {
                    copy(in, out, operation == 9 ? 65536L : (openingMap ? 272L : operation == 8 ? 16L : 128L) * 1024 * 1024);
                }
            }
            if (openingMap || operation == 2) {
                try {
                    if (operation != 10) getContentResolver().takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
                    if (operation == 2) name = displayName(uri);
                    try (FileOutputStream f = new FileOutputStream(new File(staging, "uri"))) {
                        f.write(uri.toString().getBytes(StandardCharsets.UTF_8));
                    }
                } catch (IOException | RuntimeException ignored) {
                    // Some providers grant access for this session only.
                }
            }
            finishTransfer("ok:" + name);
        } catch (Exception e) { finishTransfer("error:" + e); }
    }
}
