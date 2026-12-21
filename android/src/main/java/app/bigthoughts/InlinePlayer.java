package app.bigthoughts;

import android.graphics.ImageFormat;
import android.media.*;
import android.os.Handler;
import android.os.HandlerThread;
import java.io.FileInputStream;
import java.nio.ByteBuffer;
import java.util.concurrent.atomic.AtomicReference;

/** One local attachment at a time. Decoding and downsampling stay off the UI thread. */
final class InlinePlayer {
    private static final int WIDTH = 384, HEIGHT = 216;
    private final HandlerThread thread = new HandlerThread("Map playback");
    private final Handler worker;
    private final AtomicReference<byte[]> frame = new AtomicReference<>();
    private MediaPlayer player;
    private ImageReader reader;
    private long lastFrame;
    InlinePlayer() {
        thread.start();
        worker = new Handler(thread.getLooper());
    }
    byte[] poll() {
        byte[] value = frame.getAndSet(null);
        return value == null ? new byte[0] : value;
    }
    void play(String path, boolean video) {
        worker.post(() -> {
            release();
            frame.set(null);
            player = new MediaPlayer();
            try (FileInputStream in = new FileInputStream(path)) {
                player.setDataSource(in.getFD());
                player.setOnCompletionListener(p -> { if (p == player) finish(false); });
                player.setOnErrorListener((p, what, extra) -> { if (p == player) finish(true); return true; });
                player.setOnPreparedListener(p -> {
                    if (p != player) return;
                    try {
                        if (video && p.getVideoWidth() > 0 && p.getVideoHeight() > 0) {
                            int w = p.getVideoWidth(), h = p.getVideoHeight();
                            if ((long) w * h > 4096L * 2160) { finish(true); return; }
                            reader = ImageReader.newInstance(w, h, ImageFormat.YUV_420_888, 3);
                            reader.setOnImageAvailableListener(this::image, worker);
                            p.setSurface(reader.getSurface());
                        }
                        p.start();
                    } catch (RuntimeException e) { finish(true); }
                });
                player.prepareAsync();
            } catch (Exception e) { finish(true); }
        });
    }
    private static byte clamp(int v) { return (byte)Math.min(255, Math.max(0, v >> 8)); }
    private void image(ImageReader source) {
        if (source != reader) return;
        try (Image image = source.acquireLatestImage()) {
            long now = android.os.SystemClock.elapsedRealtime();
            if (image == null || now - lastFrame < 33 || frame.get() != null) return;
            lastFrame = now;
            Image.Plane[] planes = image.getPlanes();
            ByteBuffer y = planes[0].getBuffer(), u = planes[1].getBuffer(), v = planes[2].getBuffer();
            int w = image.getWidth(), h = image.getHeight();
            double scale = Math.min((double)WIDTH/w, (double)HEIGHT/h);
            int cols = (int)(scale*w), rows = (int)(scale*h);
            byte[] rgba = new byte[WIDTH * HEIGHT * 4];
            for (int row = 0; row < rows; row++) {
                int sy = row*h/rows;
                int offset = ((row + (HEIGHT-rows)/2)*WIDTH + (WIDTH-cols)/2)*4;
                for (int col = 0; col < cols; col++) {
                    int sx = col*w/cols;
                    int l = 298*((y.get(sy*planes[0].getRowStride()+sx)&255)-16);
                    int a = (u.get((sy/2)*planes[1].getRowStride()+(sx/2)*planes[1].getPixelStride())&255)-128;
                    int b = (v.get((sy/2)*planes[2].getRowStride()+(sx/2)*planes[2].getPixelStride())&255)-128;
                    rgba[offset++] = clamp(l+409*b+128);
                    rgba[offset++] = clamp(l-100*a-208*b+128);
                    rgba[offset++] = clamp(l+516*a+128);
                    rgba[offset++] = (byte)255;
                }
            }
            frame.set(rgba);
        } catch (RuntimeException e) { finish(true); }
    }
    private void release() {
        if (player != null) { player.release(); player = null; }
        if (reader != null) { reader.close(); reader = null; }
    }
    private void finish(boolean failed) {
        release();
        frame.set(new byte[]{(byte)(failed ? 1 : 0)});
    }
    void stop() { worker.post(() -> finish(false)); }
    void destroy() { stop(); thread.quitSafely(); }
}
