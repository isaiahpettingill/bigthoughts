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
    private File staging;
    private int operation;
    public void pickDocument(int op, String dir, String title) {
        runOnUiThread(() -> {
            staging = new File(dir);
            operation = op;
            try {
                Intent intent = new Intent(op == 2 ? Intent.ACTION_CREATE_DOCUMENT : Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType(op == 2 ? "application/vnd.bigthoughts.map" : op == 4 ? "image/*" : op == 5 ? "image/svg+xml" : "*/*");
                if (op == 2) intent.putExtra(Intent.EXTRA_TITLE, title);
                startActivityForResult(intent, 6182);
            } catch (RuntimeException e) { finishTransfer("error:" + e); }
        });
    }
    private void finishTransfer(String message) {
        File tmp = new File(staging, "pending");
        try (FileOutputStream f = new FileOutputStream(tmp)) {
            f.write(message.getBytes(StandardCharsets.UTF_8));
        } catch (IOException e) { return; }
        tmp.renameTo(new File(staging, "result"));
    }
    private String displayName(Uri uri) throws IOException {
        try (Cursor cursor = getContentResolver().query(uri, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                String name = cursor.getString(0);
                if (name != null && !name.isEmpty() && !name.contains("/") && !name.contains("\\") && !name.equals(".") && !name.equals("..")) return name;
            }
        }
        throw new IOException("Missing document name");
    }
    private static void copy(InputStream in, OutputStream out, long limit) throws IOException {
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
        if (code != 6182 || staging == null) return;
        if (status != RESULT_OK || data == null || data.getData() == null) { finishTransfer("cancel"); return; }
        Uri uri = data.getData();
        new Thread(() -> {
            try {
                String name = "";
                if (operation == 2) {
                    try (InputStream in = new FileInputStream(new File(staging, "out.bigthoughts")); OutputStream out = getContentResolver().openOutputStream(uri, "wt")) {
                        copy(in, out, Long.MAX_VALUE);
                    }
                } else {
                    name = displayName(uri);
                    File input = new File(staging, "input");
                    if (!input.mkdir()) throw new IOException("Cannot stage document");
                    try (InputStream in = getContentResolver().openInputStream(uri); OutputStream out = new FileOutputStream(new File(input, name))) {
                        copy(in, out, (operation == 1 ? 272L : 128L) * 1024 * 1024);
                    }
                }
                finishTransfer("ok:" + name);
            } catch (Exception e) { finishTransfer("error:" + e); }
        }).start();
    }
}
