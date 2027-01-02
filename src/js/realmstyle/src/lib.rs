// SPDX-License-Identifier: AGPL-3.0-or-later
//! The realm's side of RangerDOM's style in Rust (DomStyle, rangerdom_style).
//!
//! webapi.js asks its host through `__hostSync`: with `__webdom.rsx(true)`
//! which rules match an element, with `__webdom.rx(true)` also the computed
//! styles and the render nodes of whole subtrees. In EVGBrowser the host of
//! the page's engine is the realm (a child process, a Worker), so DomStyle
//! lives here, beside CEr, and answers in the same process.
//!
//! With RX the render tree names the nodes DomStyle built as `{"rx": h}`.
//! The browser keeps the page in another process, so `expand` writes them
//! into the text: each node once, numbered ("n", above webapi.js's own
//! numbers), and after that as `{"r": n}`, which DomPage takes from the
//! nodes it keeps. DomStyle builds a new node for each change and shares
//! the ones that did not change, so a frame sends what changed. A node's
//! number is kept in its `stamp`. When the browser asks for the page whole
//! (`again`), every node is sent again.
//!
//! A node that changed is compared with the one the browser has in its
//! place, and sent as what differs: `{"n": N, "m": M, "ps": {...}}` is
//! node M with those style values written over it, under the number N;
//! other members that changed come whole ("a", "c" with its children named
//! or patched in turn). On yle.fi 160 placeholders pulse, one colour each:
//! a frame was 150 kB, and is 10. `last` has the nodes sent for each
//! {"rx": h}, by their ids.

#![allow(non_snake_case)]

use ranger::cell::RefCell;
use std::collections::HashMap;
use rangerdom_json::JsonValue;
use rangerdom_style::DomStyle;
use std::rc::Rc;

pub struct RealmStyle {
    pub style: Rc<RefCell<DomStyle>>,
    /// the last number given to a node; numbers at or below `valid` were
    /// given before the browser last took the page whole
    serial: i64,
    valid: i64,
    /// nodes written whole and named again, since the start (counts)
    pub wrote: i64,
    pub named: i64,
    /// nodes sent as what changed in them
    pub patched: i64,
    /// the nodes the browser has where webapi.js named one of DomStyle's,
    /// by their ids
    last: HashMap<String, Rc<RefCell<JsonValue>>>,
    out: String,
    /// the browser's layout of a render tree, asked while a script runs
    /// (set_layout_fn): a size read after a change is laid out at once, as
    /// in a browser's forced layout. None: the host has no layout (a Web
    /// Worker), and webapi.js keeps the boxes of the last step
    layout_fn: Option<Box<dyn Fn(String) -> String>>,
}

/// DomStyle's node numbers start above webapi.js's (its delta serial)
// (numbers from 10^9, above webapi.js's; an int is 32 bits in C++)

impl RealmStyle {
    pub fn new() -> RealmStyle {
        RealmStyle { style: Rc::new(RefCell::new(DomStyle::new())), serial: 1000000000, valid: 1000000000, wrote: 0, named: 0, patched: 0, last: HashMap::new(), out: String::new(), layout_fn: None }
    }

    /// a new page: everything but the host's layout function
    pub fn reset(&mut self) {
        self.style = Rc::new(RefCell::new(DomStyle::new()));
        self.serial = 1000000000;
        self.valid = 1000000000;
        self.wrote = 0;
        self.named = 0;
        self.patched = 0;
        self.last = HashMap::new();
        self.out = String::new();
    }

    /// the browser's layout: the render tree (what changed) in, the boxes
    /// that moved out, "!" when the browser lacks a node the tree names
    pub fn set_layout_fn(&mut self, f: Box<dyn Fn(String) -> String>) {
        self.layout_fn = Some(f);
    }

    pub fn has_layout(&self) -> bool {
        self.layout_fn.is_some()
    }

    /// the page's __hostSync (PageRealm sets it, Vm::set_host_sync_fn):
    /// DomStyle's requests (U+0001 'S'); anything else is a forced layout:
    /// the render tree goes to the browser (its DomStyle nodes written out,
    /// as at the end of a step), "" when the host has no layout
    pub fn call(&mut self, request: String) -> String {
        if DomStyle::mine(&request) {
            return self.style.borrow_mut().call(&request);
        }
        if self.layout_fn.is_none() {
            return String::new();
        }
        let json: String = self.expand(request);
        let mut out: String = String::new();
        if let Some(f) = &self.layout_fn {
            out = f(json);
        }
        if out == "!" {
            // (the page comes again whole: every node written out)
            self.again();
        }
        out
    }

    /// the browser lost what it kept: every node is written whole again
    pub fn again(&mut self) {
        self.valid = self.serial;
        self.last = HashMap::new();
    }

    /// the render tree with each {"rx": h} written out (webapi.js sends
    /// one as {"n":0,"rx":h} too: the whole object is replaced)
    pub fn expand(&mut self, json: String) -> String {
        let key = "\"rx\":";
        let mut hit: i64 = json.find(key).map(|p| p as i64).unwrap_or(-1);
        if hit < 0 {
            return json;
        }
        self.out = String::new();
        let bytes = json.as_bytes();
        let n = bytes.len();
        let mut at: usize = 0;
        while hit >= 0 {
            let h0 = hit as usize;
            let from = h0 + key.len();
            let mut end = from;
            while end < n && bytes[end] >= 48 && bytes[end] <= 57 {
                end += 1;
            }
            // the object's '{': back over its other members ("n":0,)
            let mut open = h0;
            let mut ok = end > from && end < n && bytes[end] == 125;
            while ok && open > at {
                let c = bytes[open - 1];
                if c == 123 {
                    break;
                }
                if c == 125 || c == 93 || c == 91 || c == 123 {
                    ok = false;
                }
                open -= 1;
            }
            if !ok || open <= at || bytes[open - 1] != 123 {
                // (not a node of ours: kept as it is)
                self.out.push_str(&json[at..from]);
                at = from;
            } else {
                self.out.push_str(&json[at..(open - 1)]);
                let h: i64 = json[from..end].parse::<i64>().unwrap_or(-1);
                let got = self.style.borrow().ext.borrow().map.get(&h).cloned();
                if got.is_some() {
                    let node: Rc<RefCell<JsonValue>> = got.unwrap();
                    let id: String = node.borrow().getText("i");
                    let was: Option<Rc<RefCell<JsonValue>>> = self.last.get(&id).cloned();
                    self.put(&node, &was);
                    self.last.insert(id, node);
                } else {
                    self.out.push_str("null");
                }
                at = end + 1;
            }
            hit = match json[at..].find(key) {
                Some(p) => (at + p) as i64,
                None => -1,
            };
        }
        self.out.push_str(&json[at..]);
        let r = self.out.clone();
        self.out = String::new();
        r
    }

    /// v written: by its number when the browser has it, as what changed
    /// from `was` (the node the browser has in v's place) when it can be,
    /// else whole
    fn put(&mut self, v: &Rc<RefCell<JsonValue>>, was: &Option<Rc<RefCell<JsonValue>>>) {
        if v.borrow().kind != 5 {
            let t = v.borrow().toJson();
            self.out.push_str(&t);
            return;
        }
        let st = v.borrow().stamp;
        if st > self.valid {
            self.named += 1;
            self.out.push_str(&format!("{{\"r\":{}}}", st));
            return;
        }
        self.serial += 1;
        let num = self.serial;
        v.borrow_mut().stamp = num;
        self.out.push_str(&format!("{{\"n\":{}", num));
        let mut old: Rc<RefCell<JsonValue>> = JsonValue::mkNull();
        let mut patch = false;
        if was.is_some() {
            old = Rc::clone(was.as_ref().unwrap());
            patch = self.alike(v, &old);
        }
        if patch {
            self.patched += 1;
            self.out.push_str(&format!(",\"m\":{}", old.borrow().stamp));
        } else {
            self.wrote += 1;
        }
        let n = v.borrow().keys.len();
        for i in 0..n {
            let key: String = v.borrow().keys[i].clone();
            if key == "n" {
                continue;
            }
            let it: Rc<RefCell<JsonValue>> = v.borrow().items[i].clone();
            let mut before: Rc<RefCell<JsonValue>> = JsonValue::mkNull();
            if patch {
                before = old.borrow().items[i].clone();
                if key == "s" {
                    self.style(&it, &before);
                    continue;
                }
                if RealmStyle::same(&it, &before) {
                    continue;
                }
            } else if was.is_some() && key == "c" {
                before = old.borrow().get("c");
            }
            self.out.push(',');
            self.out.push_str(&JsonValue::quote(&key));
            self.out.push(':');
            if key == "c" && it.borrow().kind == 4 {
                self.kids(&it, &before);
            } else {
                let t = it.borrow().toJson();
                self.out.push_str(&t);
            }
        }
        self.out.push('}');
    }

    /// the children c, those the browser has in their places in b: the one
    /// at the same place, or where the lists differ the one of the same id
    fn kids(&mut self, c: &Rc<RefCell<JsonValue>>, b: &Rc<RefCell<JsonValue>>) {
        self.out.push('[');
        let n = c.borrow().items.len();
        let mut bn = 0;
        if b.borrow().kind == 4 {
            bn = b.borrow().items.len();
        }
        let mut byId: HashMap<String, i64> = HashMap::new();
        if bn > 0 && bn != n {
            for k in 0..bn {
                let o: Rc<RefCell<JsonValue>> = b.borrow().items[k].clone();
                byId.insert(o.borrow().getText("i"), k as i64);
            }
        }
        for k in 0..n {
            if k > 0 {
                self.out.push(',');
            }
            let kid: Rc<RefCell<JsonValue>> = c.borrow().items[k].clone();
            let mut was: Option<Rc<RefCell<JsonValue>>> = None;
            if bn == n {
                was = Some(b.borrow().items[k].clone());
            } else if bn > 0 {
                let id: String = kid.borrow().getText("i");
                let at: i64 = byId.get(&id).copied().unwrap_or(-1);
                if at >= 0 {
                    was = Some(b.borrow().items[at as usize].clone());
                }
            }
            self.put(&kid, &was);
        }
        self.out.push(']');
    }

    /// whether v can be sent as what changed from o: o is a node the
    /// browser has, of the same element, and both have the same members
    /// and the same style properties, in the same order
    fn alike(&self, v: &Rc<RefCell<JsonValue>>, o: &Rc<RefCell<JsonValue>>) -> bool {
        if o.borrow().kind != 5 || o.borrow().stamp <= self.valid {
            return false;
        }
        let id: String = v.borrow().getText("i");
        if id.is_empty() || id != o.borrow().getText("i") || v.borrow().getText("t").is_empty() {
            return false;
        }
        if !RealmStyle::sameKeys(v, o) {
            return false;
        }
        let a: Rc<RefCell<JsonValue>> = v.borrow().get("s");
        let b: Rc<RefCell<JsonValue>> = o.borrow().get("s");
        if a.borrow().kind != 5 || b.borrow().kind != 5 {
            return false;
        }
        Rc::ptr_eq(&a, &b) || RealmStyle::sameKeys(&a, &b)
    }

    /// "ps": the style's values that are not what they were
    fn style(&mut self, s: &Rc<RefCell<JsonValue>>, o: &Rc<RefCell<JsonValue>>) {
        if Rc::ptr_eq(s, o) {
            return;
        }
        let n = s.borrow().keys.len();
        let mut any = false;
        for i in 0..n {
            let a: Rc<RefCell<JsonValue>> = s.borrow().items[i].clone();
            let b: Rc<RefCell<JsonValue>> = o.borrow().items[i].clone();
            if RealmStyle::same(&a, &b) {
                continue;
            }
            if any {
                self.out.push(',');
            } else {
                self.out.push_str(",\"ps\":{");
                any = true;
            }
            let k: String = JsonValue::quote(&s.borrow().keys[i]);
            self.out.push_str(&k);
            self.out.push(':');
            let t = a.borrow().toJson();
            self.out.push_str(&t);
        }
        if any {
            self.out.push('}');
        }
    }

    fn same(a: &Rc<RefCell<JsonValue>>, b: &Rc<RefCell<JsonValue>>) -> bool {
        if Rc::ptr_eq(a, b) {
            return true;
        }
        let k = a.borrow().kind;
        if k != b.borrow().kind {
            return false;
        }
        if k == 3 {
            return a.borrow().str == b.borrow().str;
        }
        if k >= 4 && a.borrow().items.len() != b.borrow().items.len() {
            return false;
        }
        if k == 4 {
            // (children: a node is a new object when it changed)
            let n = a.borrow().items.len();
            for i in 0..n {
                let x: Rc<RefCell<JsonValue>> = a.borrow().items[i].clone();
                let y: Rc<RefCell<JsonValue>> = b.borrow().items[i].clone();
                if !Rc::ptr_eq(&x, &y) && (x.borrow().kind >= 4 || !RealmStyle::same(&x, &y)) {
                    return false;
                }
            }
            return true;
        }
        a.borrow().toJson() == b.borrow().toJson()
    }

    fn sameKeys(a: &Rc<RefCell<JsonValue>>, b: &Rc<RefCell<JsonValue>>) -> bool {
        let n = a.borrow().keys.len();
        if b.borrow().keys.len() != n {
            return false;
        }
        for i in 0..n {
            if a.borrow().keys[i] != b.borrow().keys[i] {
                return false;
            }
        }
        true
    }
}

impl Default for RealmStyle {
    fn default() -> Self {
        RealmStyle::new()
    }
}
