/*
 * Truth fixture: an anonymous class is a `new` expression, not a file (JLS 15.9.5).
 *
 * javac compiles every `new T(...) { ... }` into a class file of its own named
 * `Outer$N`, whose `InnerClasses` entry carries no `inner_name` because the class
 * has no source-level name (JVMS 4.7.8). Publishing that class file as a
 * compilation unit writes `class 1 implements Runnable { ... }` - a declaration no
 * Java program can contain, referenced from the outer body as the illegal
 * `Outer.1`. The reading the author wrote is the expression, so the recovery owes
 * it back: the supertype the expression named, the arguments it passed, and the
 * class body that followed.
 *
 * Five shapes are covered, because the compiler treats each differently:
 *
 *   1. `counted` implements an interface, declares a field of its own and captures a
 *      local. The body reaches a private field, a private method and a private
 *      static through the `access$NNN` bridges, and the local through the `val$n`
 *      field JLS 8.1.3 gives it. Neither field is printed (§5.4), so the body has to
 *      name the local and the outer members the way the source did.
 *   2. `named` extends a class and passes the superclass constructor an argument
 *      of its own. The generated constructor's parameters are the enclosing
 *      instance, then that argument, then the captured local, so the arguments
 *      leaving the site are not a leading run of them.
 *   3. `steady` runs in a static method, which has no enclosing instance to hand
 *      over: the generated constructor takes nothing, and the body writes the
 *      static field through its bridge.
 *   4. `doubled` creates two anonymous classes in one expression, so a single
 *      request holds two of them and each site has to find its own.
 *   5. `nested` creates one from inside the body of another, so that file is
 *      named `Outer$1$1` and its capture list walks `this$1` through the outer
 *      anonymous class to reach the host.
 *
 * The control is `plain`: a `new` of a declared class states no body and must keep
 * the shape it has.
 *
 * Compiled with `javac -g` (Java 8 target, no `-parameters`).
 */
public class TruthAnonymous {
    private String tag = "host";
    private static int hits;

    private String shout(String tail) {
        return tag + tail;
    }

    /** Shape 1: an interface, a member of its own, a captured local, three bridges. */
    public Runnable counted(int n) {
        return new Runnable() {
            private int seen = 1;

            @Override
            public void run() {
                seen = seen + 1;
                System.out.println(tag + shout("!") + hits + n + seen);
            }
        };
    }

    /**
     * Shape 2: a superclass constructor the author passes a value to.
     *
     * The generated constructor's parameters are the enclosing instance, then the
     * arguments the author wrote, then the captured locals - so the arguments that
     * leave the site are not a leading run of them, and the value handed to
     * `Thread` is a different expression from the one the body prints.
     */
    public Thread named(String name) {
        return new Thread(tag + name) {
            @Override
            public void run() {
                System.out.println(name);
            }
        };
    }

    /** Shape 3: no enclosing instance exists to be handed over. */
    public static Runnable steady() {
        return new Runnable() {
            @Override
            public void run() {
                hits = hits + 1;
            }
        };
    }

    /** Shape 4: two anonymous classes created by one expression. */
    public String doubled(int n) {
        return new Object() {
            @Override
            public String toString() {
                return "outer" + n;
            }
        }.toString()
            + new Object() {
                @Override
                public String toString() {
                    return tag + n;
                }
            }.toString();
    }

    /** Shape 5: an anonymous class created inside another one's body. */
    public String nested(int n) {
        return new Object() {
            @Override
            public String toString() {
                return "outer" + new Object() {
                    @Override
                    public String toString() {
                        return tag + n;
                    }
                };
            }
        }.toString();
    }

    /** Control: a creation the source wrote without a body stays one. */
    public StringBuilder plain(int capacity) {
        return new StringBuilder(capacity);
    }
}
