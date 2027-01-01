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

#![allow(non_snake_case)]

use ranger::cell::RefCell;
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
    out: String,
}

/// DomStyle's node numbers start above webapi.js's (its delta serial)
// (numbers from 10^9, above webapi.js's; an int is 32 bits in C++)

impl RealmStyle {
    pub fn new() -> RealmStyle {
        RealmStyle { style: Rc::new(RefCell::new(DomStyle::new())), serial: 1000000000, valid: 1000000000, wrote: 0, named: 0, out: String::new() }
    }

    /// the page's __hostSync (PageRealm sets it, Vm::set_host_sync_fn):
    /// DomStyle's requests (U+0001 'S'); anything else (a forced layout,
    /// which this host does not do) gets ""
    pub fn call(&self, request: String) -> String {
        if DomStyle::mine(&request) {
            return self.style.borrow_mut().call(&request);
        }
        String::new()
    }

    /// the browser lost what it kept: every node is written whole again
    pub fn again(&mut self) {
        self.valid = self.serial;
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
                    self.put(&got.unwrap());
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

    fn put(&mut self, v: &Rc<RefCell<JsonValue>>) {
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
        self.wrote += 1;
        self.out.push_str(&format!("{{\"n\":{}", num));
        let keys = v.borrow().keys.clone();
        let items = v.borrow().items.clone();
        for i in 0..keys.len() {
            if keys[i] == "n" {
                continue;
            }
            self.out.push(',');
            self.out.push_str(&JsonValue::quote(&keys[i]));
            self.out.push(':');
            let it = items[i].clone();
            if keys[i] == "c" && it.borrow().kind == 4 {
                self.out.push('[');
                let kids = it.borrow().items.clone();
                for k in 0..kids.len() {
                    if k > 0 {
                        self.out.push(',');
                    }
                    self.put(&kids[k]);
                }
                self.out.push(']');
            } else {
                let t = it.borrow().toJson();
                self.out.push_str(&t);
            }
        }
        self.out.push('}');
    }
}

impl Default for RealmStyle {
    fn default() -> Self {
        RealmStyle::new()
    }
}
