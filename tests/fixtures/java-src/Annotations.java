@Marked("type")
public class Annotations {
    @Marked("field") private int field;
    @Marked(value = "method", level = 2)
    public int compute(@Marked("param") int input) { return input + field; }
    public @Marked("type-use") String text() { return "x"; }
    @Deprecated
    public void old() { }
}
