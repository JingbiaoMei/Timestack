package io.github.jingbiaomei.timestack;

import java.awt.image.BufferedImage;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.Random;
import javax.imageio.ImageIO;

// Run the Android bridge on the host JVM without a device or Android framework.
class Native {
    native String nightscape(String folder, int count, boolean tiff, String edits, NightProgress progress);
}

class NightProgress {
    int photos, strips;
    boolean cancel, saving;

    public boolean update(int done, int rows) {
        if (rows == 0) photos = done;
        if (rows > 0) strips++;
        if (rows < 0) saving = true;
        return !cancel || rows == 0;
    }
}

public class NightscapeTest {
    private static void photos(Path dir) throws Exception {
        for (int i = 0; i < 10; i++) {
            BufferedImage image = new BufferedImage(600, 400, BufferedImage.TYPE_INT_RGB);
            var rng = new Random(42);
            for (int y = 0; y < 400; y++) {
                for (int x = 0; x < 600; x++) {
                    int level = (y < 285 ? 50 : 18) + rng.nextInt(5);
                    image.setRGB(x, y, level * 0x010101);
                }
            }
            for (int k = 0; k < 160; k++) {
                int x = 12 + rng.nextInt(540) + 3 * i;
                int y = 12 + rng.nextInt(258);
                double flux = 90 + rng.nextDouble() * 110;
                for (int u = -5; u <= 5; u++) {
                    for (int v = -5; v <= 5; v++) {
                        int level = 52 + (int)(flux * Math.exp(-(u*u + v*v) / 6.0));
                        image.setRGB(x + u, y + v, level * 0x010101);
                    }
                }
            }
            ImageIO.write(image, "jpg", dir.resolve("input-" + i).toFile());
        }
    }

    public static void main(String[] args) throws Exception {
        System.loadLibrary("timestack_jni");
        Path dir = Path.of(args[0]);
        photos(dir);
        var engine = new Native();
        var p = new NightProgress();
        p.cancel = true;
        String stopped = engine.nightscape(args[0], 10, true, "", p);
        assert stopped.contains("Cancelled") && p.photos == 10 && p.strips == 1 && !p.saving : stopped;
        assert !Files.exists(dir.resolve("result.tif"));
        p = new NightProgress();
        String done = engine.nightscape(args[0], 10, true, "", p);
        assert done.contains("\"warning\":null") && p.photos == 10 && p.strips >= 2 && p.saving : done;
        Path out = dir.resolve("result.tif");
        byte[] original = Files.readAllBytes(out);
        for (int i = 0; i < 10; i++) {
            Files.delete(dir.resolve("input-" + i));
            assert !Files.exists(dir.resolve("frame-" + i));
        }
        String brush = "[{\"sky\":false,\"radius\":0.08,\"points\":[[0.1,0.3],[0.9,0.3]]}]";
        assert engine.nightscape(args[0], 0, true, brush, p).equals("{}");
        assert !Arrays.equals(original, Files.readAllBytes(out));
        assert engine.nightscape(args[0], 0, true, brush.replace("false", "true"), p).equals("{}");
        assert Arrays.equals(original, Files.readAllBytes(out));
        assert engine.nightscape(args[0], 0, true, "[]", p).equals("{}");
        assert Arrays.equals(original, Files.readAllBytes(out));
        System.out.println("Nightscape JNI progress, cancellation, sky, ground and undo passed");
    }
}
