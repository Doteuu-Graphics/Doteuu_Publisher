package demo;

import static com.mojang.brigadier.builder.LiteralArgumentBuilder.literal;

import com.mojang.brigadier.CommandDispatcher;
import com.mojang.brigadier.builder.ArgumentBuilder;
import com.mojang.brigadier.builder.LiteralArgumentBuilder;

/** Commands whose names go through helpers. Compiled with `javac -g:none` against Brigadier's signatures. */
class HelperCommands {
    void register(CommandDispatcher<Object> d) {
        add(d, "mail", "open", "send");
        add(d, "메일", "열기", "보내기");
        d.register(home("home"));
        late(3L, d, "warp");
        again(d, "loop", 2);
        d.register(literal("plain").then(literal("one")));
    }

    private static void add(CommandDispatcher<Object> d, String root, String open, String send) {
        d.register(literal(root).executes(s -> 1).then(literal(open)).then(letter(literal(send))));
    }

    private static <T extends ArgumentBuilder<Object, T>> T letter(T to) {
        return to.then(literal("all"));
    }

    private static LiteralArgumentBuilder<Object> home(String name) {
        LiteralArgumentBuilder<Object> b = literal(name);
        return b.then(literal("set"));
    }

    private void late(long id, CommandDispatcher<Object> d, String name) {
        d.register(literal(name));
    }

    private static void again(CommandDispatcher<Object> d, String name, int n) {
        d.register(literal(name));
        if (n > 0) {
            again(d, name, n - 1);
        }
    }

    /** Nobody here calls it: its own words still count, the name it is given does not. */
    static void unused(CommandDispatcher<Object> d, String name) {
        d.register(literal(name));
        d.register(literal("lonely"));
    }
}
