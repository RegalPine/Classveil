public class DeepNested {
    public static int run(int acc) {
        if (acc > 0) {
            acc -= 1;
            for (int i1 = 0; i1 < 2; i1++) {
                acc += i1 * 1;
                if (acc > 2) {
                    acc -= 3;
                    for (int i3 = 0; i3 < 2; i3++) {
                        acc += i3 * 3;
                        if (acc > 4) {
                            acc -= 5;
                            for (int i5 = 0; i5 < 2; i5++) {
                                acc += i5 * 5;
                                if (acc > 6) {
                                    acc -= 7;
                                    for (int i7 = 0; i7 < 2; i7++) {
                                        acc += i7 * 7;
                                        if (acc > 8) {
                                            acc -= 9;
                                            for (int i9 = 0; i9 < 2; i9++) {
                                                acc += i9 * 9;
                                                if (acc > 10) {
                                                    acc -= 11;
                                                    for (int i11 = 0; i11 < 2; i11++) {
                                                        acc += i11 * 11;
                                                        if (acc > 12) {
                                                            acc -= 13;
                                                            for (int i13 = 0; i13 < 2; i13++) {
                                                                acc += i13 * 13;
                                                                if (acc > 14) {
                                                                    acc -= 15;
                                                                    for (int i15 = 0; i15 < 2; i15++) {
                                                                        acc += i15 * 15;
                                                                        if (acc > 16) {
                                                                            acc -= 17;
                                                                            for (int i17 = 0; i17 < 2; i17++) {
                                                                                acc += i17 * 17;
                                                                                if (acc > 18) {
                                                                                    acc -= 19;
                                                                                    for (int i19 = 0; i19 < 2; i19++) {
                                                                                        acc += i19 * 19;
                                                                                        if (acc > 20) {
                                                                                            acc -= 21;
                                                                                            for (int i21 = 0; i21 < 2; i21++) {
                                                                                                acc += i21 * 21;
                                                                                                if (acc > 22) {
                                                                                                    acc -= 23;
                                                                                                    for (int i23 = 0; i23 < 2; i23++) {
                                                                                                        acc += i23 * 23;
                                                                                                    }
                                                                                                }
                                                                                            }
                                                                                        }
                                                                                    }
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        return acc;
    }
}
