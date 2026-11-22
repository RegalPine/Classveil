import java.io.Closeable;
import java.io.IOException;
public class Exceptions {
    public int parse(String text) throws IOException {
        try {
            return Integer.parseInt(text);
        } catch (NumberFormatException | NullPointerException e) {
            return -1;
        } finally {
            System.gc();
        }
    }
    public void resources(Closeable c) throws IOException {
        try (Closeable auto = c) { auto.close(); }
    }
    public void rethrow() { try { throw new IllegalStateException("x"); } catch (RuntimeException e) { throw e; } }
}
