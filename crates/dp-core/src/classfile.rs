//! Reads constants out of Java class files, without running them.
//!
//! Mods declare their key bindings and commands in code: `new KeyMapping("key.x.open", 77, …)`,
//! `dispatcher.register(literal("home").then(…))`. This walks each method once, in order, with a
//! simple model of the operand stack that only follows constants, command nodes and a few known
//! values. Everything else is "unknown". It is a good guess, not proof: names built at run time
//! are not seen.

use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq)]
enum Val {
    /// End of a text made at run time from this one: `translKeybind("sort")`
    Tail(String),
    /// A mouse button, out of `Type.MOUSE.getOrCreate(n)`
    Button(i32),
    Unknown,
    Str(String),
    Int(i32),
    /// `InputConstants.Type.MOUSE`
    Mouse,
    /// `InputConstants.UNKNOWN` (no key)
    NoKey,
    /// A command node (index into `Walk::nodes`)
    Node(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub name: String,
    /// As `options.txt` writes it (`key.keyboard.m`, `key.mouse.4`, `key.keyboard.unknown`).
    /// `None`: decided at run time
    pub default: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    /// `<player>`, not a fixed word
    pub argument: bool,
    pub children: Vec<usize>,
}

#[derive(Debug, Default)]
pub struct Found {
    pub keys: Vec<Key>,
    /// Registered commands: the full words up to the first argument (`claim add`, `home`)
    pub commands: Vec<Vec<String>>,
    /// Keys whose name is only known by its end; the language file has the whole name
    pub tails: Vec<Key>,
    /// Names of keys only the mod's authors get
    pub debug: Vec<String>,
}

struct Reader<'a>(&'a [u8], usize);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.0.get(self.1..self.1.checked_add(n)?)?;
        self.1 += n;
        Some(s)
    }
    fn u1(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u2(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }
    fn u4(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

enum Const {
    Utf8(String),
    Int(i32),
    /// Class, String: index of the text
    Ref(u16),
    /// Field, method: class, name and type
    Member(u16, u16),
    NameType(u16, u16),
    /// invokedynamic: name and type
    Dynamic(u16),
    Other,
}

struct Pool(Vec<Const>);

impl Pool {
    fn read(r: &mut Reader) -> Option<Self> {
        let n = r.u2()? as usize;
        let mut v = Vec::with_capacity(n);
        v.push(Const::Other);
        while v.len() < n {
            let c = match r.u1()? {
                1 => {
                    let len = r.u2()? as usize;
                    Const::Utf8(String::from_utf8_lossy(r.take(len)?).into_owned())
                }
                3 => Const::Int(r.u4()? as i32),
                4 => {
                    r.u4()?;
                    Const::Other
                }
                5 | 6 => {
                    r.take(8)?;
                    v.push(Const::Other); // takes two places
                    Const::Other
                }
                7 | 8 | 16 | 19 | 20 => Const::Ref(r.u2()?),
                9..=11 => Const::Member(r.u2()?, r.u2()?),
                12 => Const::NameType(r.u2()?, r.u2()?),
                15 => {
                    r.take(3)?;
                    Const::Other
                }
                17 | 18 => {
                    r.u2()?;
                    Const::Dynamic(r.u2()?)
                }
                _ => return None,
            };
            v.push(c);
        }
        Some(Self(v))
    }
    fn text(&self, i: u16) -> &str {
        match self.0.get(i as usize) {
            Some(Const::Utf8(s)) => s,
            Some(Const::Ref(i)) => match self.0.get(*i as usize) {
                Some(Const::Utf8(s)) => s,
                _ => "",
            },
            _ => "",
        }
    }
    /// (class, name, descriptor)
    fn member(&self, i: u16) -> (&str, &str, &str) {
        match self.0.get(i as usize) {
            Some(Const::Member(c, nt)) => {
                let (n, d) = self.name_type(*nt);
                (self.text(*c), n, d)
            }
            Some(Const::Dynamic(nt)) => {
                let (n, d) = self.name_type(*nt);
                ("", n, d)
            }
            _ => ("", "", "()V"),
        }
    }
    fn name_type(&self, i: u16) -> (&str, &str) {
        match self.0.get(i as usize) {
            Some(Const::NameType(n, d)) => (self.text(*n), self.text(*d)),
            _ => ("", "()V"),
        }
    }
}

/// Types of the arguments, and the return type
fn descriptor(d: &str) -> (Vec<&str>, &str) {
    let mut args = Vec::new();
    let Some(end) = d.find(')') else { return (args, "V") };
    let inner = &d[1.min(end)..end];
    let b = inner.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        while i < b.len() && b[i] == b'[' {
            i += 1;
        }
        if b.get(i) == Some(&b'L') {
            i = inner[i..].find(';').map_or(b.len(), |n| i + n + 1);
        } else {
            i += 1;
        }
        args.push(inner.get(start..i).unwrap_or(""));
    }
    (args, &d[end + 1..])
}

/// GLFW code → the name `options.txt` uses. Other codes are kept as the game writes them.
fn key_name(code: i32, mouse: bool) -> Option<String> {
    if mouse {
        return Some(match code {
            0 => "key.mouse.left".into(),
            1 => "key.mouse.right".into(),
            2 => "key.mouse.middle".into(),
            3..=7 => format!("key.mouse.{}", code + 1),
            _ => return None,
        });
    }
    let named = match code {
        -1 | 0 => "unknown",
        32 => "space",
        39 => "apostrophe",
        44 => "comma",
        45 => "minus",
        46 => "period",
        47 => "slash",
        59 => "semicolon",
        61 => "equal",
        91 => "left.bracket",
        92 => "backslash",
        93 => "right.bracket",
        96 => "grave.accent",
        256 => "escape",
        257 => "enter",
        258 => "tab",
        259 => "backspace",
        260 => "insert",
        261 => "delete",
        262 => "right",
        263 => "left",
        264 => "down",
        265 => "up",
        266 => "page.up",
        267 => "page.down",
        268 => "home",
        269 => "end",
        280 => "caps.lock",
        281 => "scroll.lock",
        282 => "num.lock",
        283 => "print.screen",
        284 => "pause",
        330 => "keypad.decimal",
        331 => "keypad.divide",
        332 => "keypad.multiply",
        333 => "keypad.subtract",
        334 => "keypad.add",
        335 => "keypad.enter",
        336 => "keypad.equal",
        340 => "left.shift",
        341 => "left.control",
        342 => "left.alt",
        343 => "left.win",
        344 => "right.shift",
        345 => "right.control",
        346 => "right.alt",
        347 => "right.win",
        348 => "menu",
        48..=57 => return Some(format!("key.keyboard.{}", code - 48)),
        65..=90 => return Some(format!("key.keyboard.{}", (code as u8 as char).to_ascii_lowercase())),
        290..=314 => return Some(format!("key.keyboard.f{}", code - 289)),
        320..=329 => return Some(format!("key.keyboard.keypad.{}", code - 320)),
        _ => return None,
    };
    Some(format!("key.keyboard.{named}"))
}

/// The game's key binding class: official names, Fabric's intermediary name, Yarn
const KEY_CLASSES: [&str; 3] = [
    "net/minecraft/client/KeyMapping",
    "net/minecraft/class_304",
    "net/minecraft/client/option/KeyBinding",
];

/// How deep and how often calls inside a class are followed
const MAX_DEPTH: usize = 4;
const MAX_FOLLOWED: usize = 400;

struct Method<'a> {
    name: &'a str,
    desc: &'a str,
    code: &'a [u8],
}

struct Walk<'a> {
    pool: &'a Pool,
    /// The class being read, and its methods
    class: &'a str,
    methods: &'a [Method<'a>],
    depth: usize,
    followed: usize,
    /// Methods (by index) whose commands are known from the calls to them
    understood: HashSet<usize>,
    /// What the method being walked gives back
    returned: Val,
    is_key_class: &'a dyn Fn(&str) -> bool,
    stack: Vec<Val>,
    locals: HashMap<u16, Val>,
    nodes: Vec<Node>,
    registered: Vec<usize>,
    /// A command was registered whose node is not known
    lost: bool,
    found: &'a mut Found,
}

impl Walk<'_> {
    fn pop(&mut self) -> Val {
        self.stack.pop().unwrap_or(Val::Unknown)
    }
    fn popn(&mut self, n: usize) {
        for _ in 0..n {
            self.pop();
        }
    }
    fn unknown(&mut self, pops: usize, pushes: usize) {
        self.popn(pops);
        self.stack.extend(std::iter::repeat_n(Val::Unknown, pushes));
    }

    fn constant(&mut self, i: u16) {
        let v = match self.pool.0.get(i as usize) {
            Some(Const::Int(n)) => Val::Int(*n),
            Some(Const::Ref(_)) => Val::Str(self.pool.text(i).to_owned()),
            _ => Val::Unknown,
        };
        self.stack.push(v);
    }

    fn key(&mut self, owner: &str, args: &[Val], types: &[&str], ret: &str) {
        let constructor = (self.is_key_class)(owner);
        // the first text is the name; one made at run time is not known (the next text is the category)
        let Some(text) = types.iter().position(|t| *t == "Ljava/lang/String;").map(|i| &args[i]) else {
            return;
        };
        let code_at = types
            .iter()
            .position(|t| *t == "I" || t.ends_with("InputConstants$Key;") || t.ends_with("class_3675$class_306;"));
        let makes_key = ret
            .strip_prefix('L')
            .is_some_and(|r| (self.is_key_class)(r.trim_end_matches(';')));
        let (name, tail) = match text {
            Val::Str(s) if makes_key && !constructor && !s.contains('.') => (s, true),
            Val::Str(s) => (s, false),
            Val::Tail(s) if constructor || makes_key => (s, true),
            _ => return,
        };
        // a mod's own helper: its first text must look like a key's name
        if !constructor
            && !tail
            && !(name.starts_with("key.")
                && code_at.is_some()
                && !name.starts_with("key.categor")
                && !name.starts_with("key.keyboard"))
        {
            return;
        }
        if name.is_empty()
            || name.len() > 120
            || name.contains("categor")
            || name.contains("modmenu.")
            || name.chars().any(|c| c.is_whitespace() && c != ' ')
        {
            return;
        }
        let mouse = args.contains(&Val::Mouse);
        let default = match code_at.map(|i| &args[i]) {
            Some(Val::Int(n)) => key_name(*n, mouse),
            Some(Val::Button(n)) => key_name(*n, true),
            _ if args.contains(&Val::NoKey) => key_name(-1, false),
            _ => None,
        };
        let list = if tail {
            &mut self.found.tails
        } else {
            &mut self.found.keys
        };
        match list.iter_mut().find(|k| k.name == *name) {
            Some(k) => k.default = k.default.take().or(default),
            None => list.push(Key {
                name: name.clone(),
                default,
            }),
        }
    }

    /// Names often come through a helper: `add(dispatcher, "mail")`, `register(home("home"))`.
    /// Walks a method of the same class with the values it is called with; what it gives back
    /// when that is a command node.
    fn follow(&mut self, name: &str, desc: &str, types: &[&str], ret: &str, args: &[Val], instance: bool) -> Option<Val> {
        let builder = ret.contains("ArgumentBuilder") || ret.contains("CommandNode");
        let registers = types.iter().any(|t| t.ends_with("brigadier/CommandDispatcher;")) && args.iter().any(|a| matches!(a, Val::Str(_)));
        if !(builder || registers) || self.depth >= MAX_DEPTH || self.followed >= MAX_FOLLOWED {
            return None;
        }
        let at = self.methods.iter().position(|m| m.name == name && m.desc == desc)?;
        let mut locals = HashMap::new();
        let mut slot = u16::from(instance);
        for (t, a) in types.iter().zip(args) {
            locals.insert(slot, a.clone());
            slot += if matches!(*t, "J" | "D") { 2 } else { 1 };
        }
        self.followed += 1;
        self.depth += 1;
        let stack = std::mem::take(&mut self.stack);
        let outer = std::mem::replace(&mut self.locals, locals);
        let returned = std::mem::replace(&mut self.returned, Val::Unknown);
        let (lost, known) = (self.lost, self.registered.len());
        let _ = self.run(self.methods[at].code);
        self.depth -= 1;
        self.stack = stack;
        self.locals = outer;
        self.lost = lost;
        let result = std::mem::replace(&mut self.returned, returned);
        let node = matches!(result, Val::Node(_));
        if node || self.registered.len() > known {
            self.understood.insert(at);
        }
        node.then_some(result)
    }

    fn call(&mut self, op: u8, i: u16) {
        let (owner, name, desc) = self.pool.member(i);
        let (types, ret) = descriptor(desc);
        let mut args: Vec<Val> = (0..types.len()).map(|_| self.pop()).collect();
        args.reverse();
        let receiver = (op == 0xb6 || op == 0xb7 || op == 0xb9).then(|| self.pop());
        self.key(owner, &args, &types, ret);
        let mut result = Val::Unknown;
        let node = |w: &mut Self, name: &str, argument: bool| {
            w.nodes.push(Node {
                name: name.to_owned(),
                argument,
                children: Vec::new(),
            });
            Val::Node(w.nodes.len() - 1)
        };
        // brigadier: literal("x") and argument("x", type), by the builder they return
        let literal = ret.contains("LiteralArgumentBuilder") && receiver.is_none();
        let argument = ret.contains("RequiredArgumentBuilder") && receiver.is_none();
        let followed = if owner == self.class {
            self.follow(name, desc, &types, ret, &args, receiver.is_some())
        } else {
            None
        };
        match (&receiver, args.first()) {
            _ if followed.is_some() => result = followed.unwrap_or(Val::Unknown),
            (None, Some(Val::Str(s))) if literal => result = node(self, s, false),
            (None, Some(Val::Str(s))) if argument => result = node(self, s, true),
            // node.then(child): the same node, one child more; requires(), executes(): the same node
            (Some(Val::Node(n)), first) if ret.starts_with('L') => {
                if name == "then"
                    && let Some(Val::Node(c)) = first
                    && c != n
                {
                    self.nodes[*n].children.push(*c);
                }
                if ret.contains("Builder") || ret.contains("CommandNode") {
                    result = Val::Node(*n);
                }
            }
            (Some(Val::NoKey), _) if ret == "I" => result = Val::Int(-1),
            (Some(Val::Int(n)), None) if ret == "I" => result = Val::Int(*n),
            (Some(Val::Button(n)), None) if ret == "I" => result = Val::Button(*n),
            // Type.KEYSYM.getOrCreate(66)
            (Some(kind), Some(Val::Int(n)))
                if ret.ends_with("InputConstants$Key;") || ret.ends_with("class_3675$class_306;") =>
            {
                result = if *kind == Val::Mouse {
                    Val::Button(*n)
                } else {
                    Val::Int(*n)
                };
            }
            (_, Some(Val::Str(s) | Val::Tail(s)))
                if args.len() == 1 && ret == "Ljava/lang/String;" && !s.is_empty() =>
            {
                result = Val::Tail(s.clone())
            }
            _ => {}
        }
        // a mod's helper that takes a node and gives it back ("with this permission")
        if result == Val::Unknown
            && (ret.contains("ArgumentBuilder") || ret.contains("CommandNode"))
            && let Some(n) = args.iter().find(|a| matches!(a, Val::Node(_)))
        {
            result = n.clone();
        }
        if owner.ends_with("brigadier/CommandDispatcher") && name == "register" {
            match args.first() {
                Some(Val::Node(n)) => self.registered.push(*n),
                _ => self.lost = true,
            }
        }
        if ret != "V" {
            self.stack.push(result);
        }
    }

    fn field(&mut self, op: u8, i: u16) {
        let (owner, name, desc) = self.pool.member(i);
        match op {
            0xb2 => {
                let v = if desc.ends_with("InputConstants$Type;")
                    || desc.ends_with("class_3675$class_307;")
                    || desc.ends_with("InputUtil$Type;")
                {
                    if name == "MOUSE" || name == "field_1672" {
                        Val::Mouse
                    } else {
                        Val::Unknown
                    }
                } else if (owner.ends_with("InputConstants") && name == "UNKNOWN")
                    || (owner.ends_with("class_3675") && name == "field_16237")
                {
                    Val::NoKey
                } else {
                    Val::Unknown
                };
                self.stack.push(v);
            }
            0xb3 => self.popn(1),
            0xb4 => self.unknown(1, 1),
            _ => self.popn(2),
        }
    }

    fn run(&mut self, code: &[u8]) -> Option<()> {
        let mut r = Reader(code, 0);
        while r.1 < code.len() {
            let at = r.1;
            let op = r.u1()?;
            match op {
                0x00 | 0x84 | 0xc4 => match op {
                    0x84 => {
                        r.take(2)?;
                    }
                    0xc4 => {
                        // wide
                        let inner = r.u1()?;
                        let i = r.u2()?;
                        match inner {
                            0x84 => {
                                r.take(2)?;
                            }
                            0x15..=0x19 => self.stack.push(self.locals.get(&i).cloned().unwrap_or(Val::Unknown)),
                            0x36..=0x3a => {
                                let v = self.pop();
                                self.locals.insert(i, v);
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                },
                0x01 | 0x09..=0x0f => self.stack.push(Val::Unknown),
                0x02..=0x08 => self.stack.push(Val::Int(i32::from(op) - 3)),
                0x10 => {
                    let v = r.u1()? as i8;
                    self.stack.push(Val::Int(v.into()));
                }
                0x11 => {
                    let v = r.u2()? as i16;
                    self.stack.push(Val::Int(v.into()));
                }
                0x12 => {
                    let i = r.u1()?;
                    self.constant(i.into());
                }
                0x13 | 0x14 => {
                    let i = r.u2()?;
                    self.constant(i);
                }
                0x15..=0x19 => {
                    let i = r.u1()?;
                    self.stack
                        .push(self.locals.get(&i.into()).cloned().unwrap_or(Val::Unknown));
                }
                0x1a..=0x2d => {
                    let i = u16::from((op - 0x1a) % 4);
                    self.stack.push(self.locals.get(&i).cloned().unwrap_or(Val::Unknown));
                }
                0x2e..=0x35 => self.unknown(2, 1),
                0x36..=0x3a => {
                    let i = r.u1()?;
                    let v = self.pop();
                    self.locals.insert(i.into(), v);
                }
                0x3b..=0x4e => {
                    let v = self.pop();
                    self.locals.insert(u16::from((op - 0x3b) % 4), v);
                }
                0x4f..=0x56 => self.popn(3),
                0x57 | 0x58 => self.popn(1),
                0x59 | 0x5c => {
                    let v = self.stack.last().cloned().unwrap_or(Val::Unknown);
                    self.stack.push(v);
                }
                0x5a | 0x5b | 0x5d | 0x5e => {
                    let (a, b) = (self.pop(), self.pop());
                    self.stack.extend([a.clone(), b, a]);
                }
                0x5f => {
                    let (a, b) = (self.pop(), self.pop());
                    self.stack.extend([a, b]);
                }
                0x60..=0x73 | 0x78..=0x83 | 0x94..=0x98 => self.unknown(2, 1),
                0x74..=0x77 | 0x85..=0x93 => self.unknown(1, 1),
                0x99..=0x9e | 0xc6 | 0xc7 => {
                    r.take(2)?;
                    self.popn(1);
                }
                0x9f..=0xa6 => {
                    r.take(2)?;
                    self.popn(2);
                }
                0xa7 => {
                    // the two arms of `a ? b : c` each leave a value: keep one
                    r.take(2)?;
                    self.popn(1);
                }
                0xc8 => {
                    r.take(4)?;
                    self.popn(1);
                }
                0xa8 | 0xa9 | 0xc9 => return None, // jsr, ret: not in modern classes
                0xaa | 0xab => {
                    r.take((4 - (at + 1) % 4) % 4)?;
                    r.u4()?;
                    if op == 0xaa {
                        let (low, high) = (r.u4()? as i32, r.u4()? as i32);
                        let n = usize::try_from(i64::from(high) - i64::from(low) + 1).ok()?;
                        r.take(n.checked_mul(4)?)?;
                    } else {
                        let n = r.u4()? as usize;
                        r.take(n.checked_mul(8)?)?;
                    }
                    self.stack.clear();
                }
                0xb0 => {
                    let v = self.pop();
                    if matches!(v, Val::Node(_)) {
                        self.returned = v;
                    }
                    self.stack.clear();
                }
                0xac..=0xaf | 0xb1 | 0xbf => self.stack.clear(),
                0xb2..=0xb5 => {
                    let i = r.u2()?;
                    self.field(op, i);
                }
                0xb6..=0xb8 => {
                    let i = r.u2()?;
                    self.call(op, i);
                }
                0xb9 | 0xba => {
                    let i = r.u2()?;
                    r.take(2)?;
                    self.call(op, i);
                }
                0xbb => {
                    r.take(2)?;
                    self.stack.push(Val::Unknown);
                }
                0xbc => {
                    r.take(1)?;
                    self.unknown(1, 1);
                }
                0xbd => {
                    r.take(2)?;
                    self.unknown(1, 1);
                }
                0xbe => self.unknown(1, 1),
                0xc0 => {
                    r.take(2)?; // checkcast: the same value
                }
                0xc1 => {
                    r.take(2)?;
                    self.unknown(1, 1);
                }
                0xc2 | 0xc3 => self.popn(1),
                0xc5 => {
                    r.take(2)?;
                    let n = r.u1()?;
                    self.unknown(n.into(), 1);
                }
                _ => return None,
            }
            if self.stack.len() > 4096 {
                return None;
            }
        }
        Some(())
    }

    fn commands(&mut self) {
        // registered through a helper: nodes that are nobody's child are the roots
        if self.lost {
            let children: HashSet<usize> =
                self.nodes.iter().flat_map(|n| n.children.iter().copied()).collect();
            for i in 0..self.nodes.len() {
                if !self.nodes[i].argument && !children.contains(&i) && !self.registered.contains(&i) {
                    self.registered.push(i);
                }
            }
        }
        for root in std::mem::take(&mut self.registered) {
            self.spell(root, &mut Vec::new());
        }
    }

    fn spell(&mut self, i: usize, words: &mut Vec<String>) {
        let n = self.nodes[i].clone();
        if n.argument
            || n.name.is_empty()
            || n.name.contains(|c: char| c.is_whitespace() || c == ':')
            || words.len() >= 4
        {
            return;
        }
        words.push(n.name);
        if !self.found.commands.contains(words) && self.found.commands.len() < 2000 {
            self.found.commands.push(words.clone());
        }
        for c in n.children {
            if c != i {
                self.spell(c, words);
            }
        }
        words.pop();
    }
}

/// Names a class and the one it extends
pub fn names(bytes: &[u8]) -> Option<(String, String)> {
    let mut r = Reader(bytes, 0);
    if r.u4()? != 0xcafe_babe {
        return None;
    }
    r.u4()?;
    let pool = Pool::read(&mut r)?;
    r.u2()?;
    let (this, parent) = (r.u2()?, r.u2()?);
    Some((pool.text(this).to_owned(), pool.text(parent).to_owned()))
}

/// Worth walking: the class mentions key bindings or the command library
pub fn interesting(bytes: &[u8], own: &[String]) -> bool {
    let has = |w: &str| bytes.windows(w.len()).any(|x| x == w.as_bytes());
    KEY_CLASSES.iter().any(|k| has(k)) || has("com/mojang/brigadier") || own.iter().any(|k| has(k))
}

/// Reads one class. `own`: the jar's own classes that extend the key binding class.
pub fn read(bytes: &[u8], own: &[String], found: &mut Found) -> Option<()> {
    let mut r = Reader(bytes, 0);
    if r.u4()? != 0xcafe_babe {
        return None;
    }
    r.u4()?;
    let pool = Pool::read(&mut r)?;
    r.take(2)?;
    let class = pool.text(r.u2()?);
    r.take(2)?;
    let n = r.u2()? as usize;
    r.take(n * 2)?;
    // `DebugKeybindings`: for the mod's authors, not in a player's game
    let debug = names(bytes).is_some_and(|(this, _)| this.rsplit('/').next().is_some_and(|c| c.starts_with("Debug")));
    let known = (found.keys.len(), found.tails.len());
    let is_key_class = |c: &str| KEY_CLASSES.contains(&c) || own.iter().any(|o| o == c);
    let mut methods = Vec::new();
    for part in 0..2 {
        for _ in 0..r.u2()? {
            r.take(2)?;
            let (method, desc) = (pool.text(r.u2()?), pool.text(r.u2()?));
            for _ in 0..r.u2()? {
                let name = pool.text(r.u2()?);
                let len = r.u4()? as usize;
                let body = r.take(len)?;
                if part == 1 && name == "Code" {
                    let mut c = Reader(body, 4);
                    let len = c.u4()? as usize;
                    let code = c.take(len)?;
                    methods.push(Method { name: method, desc, code });
                }
            }
        }
    }
    let mut commands: Vec<Vec<Vec<String>>> = Vec::new();
    let mut understood = HashSet::new();
    let before = std::mem::take(&mut found.commands);
    for m in &methods {
        let mut w = Walk {
            pool: &pool,
            class,
            methods: &methods,
            depth: 0,
            followed: 0,
            understood: std::mem::take(&mut understood),
            returned: Val::Unknown,
            is_key_class: &is_key_class,
            stack: Vec::new(),
            locals: HashMap::new(),
            nodes: Vec::new(),
            registered: Vec::new(),
            lost: false,
            found,
        };
        let _ = w.run(m.code);
        w.commands();
        understood = std::mem::take(&mut w.understood);
        commands.push(std::mem::take(&mut found.commands));
    }
    found.commands = before;
    // a helper on its own does not know the names it is called with: the calls do
    for (_, list) in commands.into_iter().enumerate().filter(|(i, _)| !understood.contains(i)) {
        for c in list {
            if !found.commands.contains(&c) && found.commands.len() < 2000 {
                found.commands.push(c);
            }
        }
    }
    if debug {
        found.debug.extend(found.keys.drain(known.0..).map(|k| k.name));
        found.tails.truncate(known.1);
    }
    Some(())
}

pub fn is_key_class(name: &str) -> bool {
    KEY_CLASSES.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptors_and_key_names() {
        assert_eq!(
            descriptor("(Ljava/lang/String;I[[JLa/B;)V"),
            (vec!["Ljava/lang/String;", "I", "[[J", "La/B;"], "V")
        );
        assert_eq!(key_name(77, false).as_deref(), Some("key.keyboard.m"));
        assert_eq!(key_name(-1, false).as_deref(), Some("key.keyboard.unknown"));
        assert_eq!(key_name(3, true).as_deref(), Some("key.mouse.4"));
        assert_eq!(key_name(295, false).as_deref(), Some("key.keyboard.f6"));
        assert_eq!(key_name(999, false), None);
    }

    #[test]
    fn names_given_to_a_helper_are_found() {
        let mut found = Found::default();
        read(include_bytes!("../tests/data/HelperCommands.class"), &[], &mut found).unwrap();
        let mut commands: Vec<String> = found.commands.iter().map(|c| c.join(" ")).collect();
        commands.sort();
        assert_eq!(
            commands,
            [
                "home",
                "home set",
                "lonely",
                "loop",
                "mail",
                "mail open",
                "mail send",
                "mail send all",
                "plain",
                "plain one",
                "warp",
                "메일",
                "메일 보내기",
                "메일 보내기 all",
                "메일 열기",
            ]
        );
    }

    #[test]
    fn broken_classes_are_left_alone() {
        let mut found = Found::default();
        for bytes in [
            &b""[..],
            b"\xca\xfe\xba\xbe",
            b"\xca\xfe\xba\xbe\0\0\0\x41\xff\xff\x01\xff\xff",
        ] {
            assert!(read(bytes, &[], &mut found).is_none());
        }
        assert!(found.keys.is_empty());
    }
}
