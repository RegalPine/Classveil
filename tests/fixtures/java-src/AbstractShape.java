public abstract class AbstractShape implements Shape {
    protected final String name;
    protected AbstractShape(String name) { this.name = name; }
    public abstract double area();
    public String name() { return name; }
}
