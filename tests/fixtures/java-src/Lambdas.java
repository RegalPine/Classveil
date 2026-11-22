import java.util.Comparator;
import java.util.function.Function;
public class Lambdas {
    public Runnable task() { return () -> System.out.println("run"); }
    public Comparator<String> byLength() { return Comparator.comparingInt(String::length); }
    public Function<Integer, Integer> adder(int n) { return x -> x + n; }
    public int apply(Function<Integer, Integer> f, int v) { return f.apply(v); }
}
