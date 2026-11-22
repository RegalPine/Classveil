public enum Color {
    RED(0xFF0000), GREEN(0x00FF00), BLUE(0x0000FF);
    private final int rgb;
    Color(int rgb) { this.rgb = rgb; }
    public int rgb() { return rgb; }
    public static Color fromRgb(int rgb) {
        for (Color c : values()) { if (c.rgb == rgb) return c; }
        throw new IllegalArgumentException("unknown rgb");
    }
}
