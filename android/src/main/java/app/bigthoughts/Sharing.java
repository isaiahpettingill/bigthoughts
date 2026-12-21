package app.bigthoughts;

import android.content.*;
import android.net.Uri;
import android.webkit.MimeTypeMap;
import androidx.core.content.FileProvider;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.concurrent.*;
import org.json.*;

final class Sharing {
    private static final long LIMIT = 128L << 20;
    private static final BlockingQueue<String> inbox = new ArrayBlockingQueue<>(8);
    private static final ExecutorService worker = Executors.newSingleThreadExecutor();
    private final MapActivity activity;
    Sharing(MapActivity activity) { this.activity = activity; }

    private static void error(Exception e) {
        inbox.offer("{\"error\":" + JSONObject.quote(e.toString()) + "}");
    }
    void receive(Intent intent) { receive(intent, null); }
    private void receive(Intent intent, String token) {
        String action = intent.getAction();
        if (!Intent.ACTION_SEND.equals(action) && !Intent.ACTION_SEND_MULTIPLE.equals(action)) return;
        worker.execute(() -> {
            ArrayList<File> staged = new ArrayList<>();
            try {
                CharSequence value = intent.getCharSequenceExtra(Intent.EXTRA_TEXT);
                Set<Uri> uris = new LinkedHashSet<>();
                if (Intent.ACTION_SEND_MULTIPLE.equals(action)) {
                    ArrayList<Uri> all = intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
                    if (all != null) uris.addAll(all);
                } else {
                    Uri uri = intent.getParcelableExtra(Intent.EXTRA_STREAM);
                    if (uri != null) uris.add(uri);
                }
                ClipData clip = intent.getClipData();
                if (clip != null) for (int i = 0; i < clip.getItemCount(); i++) {
                    ClipData.Item item = clip.getItemAt(i);
                    if (value == null) value = item.getText();
                    if (item.getUri() != null) uris.add(item.getUri());
                }
                if (uris.size() > 32) throw new IOException("Too many attachments");
                JSONArray files = new JSONArray();
                long left = LIMIT;
                ContentResolver resolver = activity.getContentResolver();
                for (Uri uri : uris) {
                    if ("https".equals(uri.getScheme()) || "http".equals(uri.getScheme())) {
                        if (value == null) value = uri.toString();
                        continue;
                    }
                    if (!"content".equals(uri.getScheme()) || "app.bigthoughts.shared".equals(uri.getAuthority()))
                        throw new IOException("Invalid attachment URI");
                    String name;
                    try { name = activity.displayName(uri); } catch (IOException e) { name = "attachment"; }
                    String type = resolver.getType(uri);
                    if (type == null) type = intent.getType();
                    String ext = MimeTypeMap.getSingleton().getExtensionFromMimeType(type);
                    if (ext != null && !name.contains(".")) name += "." + ext;
                    File file = File.createTempFile("incoming-", ".tmp", activity.getCacheDir());
                    staged.add(file);
                    try (InputStream in = resolver.openInputStream(uri); OutputStream out = new FileOutputStream(file)) {
                        MapActivity.copy(in, out, left);
                    }
                    left -= file.length();
                    files.put(new JSONArray().put(name).put(file.getPath()));
                }
                String text = value == null ? "" : value.toString();
                if (text.isEmpty() && staged.isEmpty()) throw new IOException("Empty share");
                if (!inbox.offer(new JSONObject().put("text", text).put("files", files).put("token", token).toString()))
                    throw new IOException("Too many pending shares");
            } catch (Exception e) {
                for (File file : staged) file.delete();
                error(e);
            }
        });
    }
    private void send(String text, JSONArray paths) {
        worker.execute(() -> {
            try {
                File root = new File(activity.getCacheDir(), "outgoing");
                root.mkdirs();
                File[] old = root.listFiles();
                if (old != null) for (File dir : old) {
                    if (dir.lastModified() > System.currentTimeMillis() - 86400000L) continue;
                    File[] files = dir.listFiles();
                    if (files != null) for (File file : files) file.delete();
                    dir.delete();
                }
                List<Uri> streams = new ArrayList<>();
                String type = null;
                long left = LIMIT;
                for (int i = 0; i < paths.length(); i++) {
                    File source = new File(paths.getString(i));
                    File dir = new File(root, UUID.randomUUID().toString());
                    if (!dir.mkdir()) throw new IOException("Cannot stage attachment");
                    File file = new File(dir, source.getName());
                    try (InputStream in = new FileInputStream(source); OutputStream out = new FileOutputStream(file)) {
                        MapActivity.copy(in, out, left);
                    }
                    left -= file.length();
                    Uri uri = FileProvider.getUriForFile(activity, "app.bigthoughts.shared", file);
                    streams.add(uri);
                    String mime = activity.getContentResolver().getType(uri);
                    type = type == null || type.equals(mime) ? mime : "*/*";
                }
                Intent send = new Intent(streams.size() > 1 ? Intent.ACTION_SEND_MULTIPLE : Intent.ACTION_SEND);
                send.setType(type == null ? "text/plain" : type);
                if (!text.isEmpty()) send.putExtra(Intent.EXTRA_TEXT, text);
                if (!streams.isEmpty()) {
                    if (streams.size() == 1) send.putExtra(Intent.EXTRA_STREAM, streams.get(0));
                    else send.putParcelableArrayListExtra(Intent.EXTRA_STREAM, new ArrayList<>(streams));
                    ClipData data = ClipData.newRawUri("BigThoughts", streams.get(0));
                    for (int i = 1; i < streams.size(); i++) data.addItem(new ClipData.Item(streams.get(i)));
                    send.setClipData(data);
                    send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                }
                activity.runOnUiThread(() -> {
                    try { activity.startActivity(Intent.createChooser(send, null)); }
                    catch (Exception e) { error(e); }
                });
            } catch (Exception e) { error(e); }
        });
    }
    byte[] exchange(String request) {
        try {
            if (request.isEmpty()) {
                String next = inbox.poll();
                return next == null ? new byte[0] : next.getBytes(StandardCharsets.UTF_8);
            }
            JSONObject cmd = new JSONObject(request);
            if (cmd.has("send")) send(cmd.getString("send"), cmd.getJSONArray("files"));
            else {
                ClipboardManager clipboard = activity.getSystemService(ClipboardManager.class);
                if (cmd.has("copy")) clipboard.setPrimaryClip(ClipData.newPlainText("BigThoughts", cmd.getString("copy")));
                else {
                    ClipData data = clipboard.getPrimaryClip();
                    if (data == null || data.getItemCount() == 0) throw new IOException("Clipboard is empty");
                    ClipData.Item item = data.getItemAt(0);
                    if (item.getText() == null && item.getUri() != null) {
                        receive(new Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, item.getUri()), cmd.getString("paste"));
                    } else if (item.getText() != null) return item.getText().toString().getBytes(StandardCharsets.UTF_8);
                }
            }
        } catch (Exception e) { error(e); }
        return new byte[0];
    }
}
