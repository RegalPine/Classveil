package com.example;

import com.example.util.Counter;

/**
 * Packaged fixture for the explorer's package grouping (DT-029).
 *
 * Every other corpus sample sits in the default package, so nothing before this
 * file could say whether a recovered class carries its package through the
 * result store into the source tree.
 */
public class Greeter {
    private final Counter counter = new Counter();

    public String greet(String who) {
        counter.bump();
        return "hello " + who + " #" + counter.total();
    }
}
