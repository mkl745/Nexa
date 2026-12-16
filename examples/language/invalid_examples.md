# Compile-fail examples (negative conformance)

Each case is compiled separately as Core-2027 unless a profile is stated. Expected stable codes/categories are in the right column. Snippets are intentionally invalid.

| ID | Source | Expected |
|---|---|---|
| N01 | `let x = "unterminated` | E0002 syntax |
| N02 | `fn main( { }` | E0002 syntax |
| N03 | `fn f() -> I32 { missing }` | E0101 unresolved name |
| N04 | `fn f() { let x = 1; let x = 2; }` | E0102 duplicate same scope |
| N05 | `mod x;` with both `x.nx` and `x/mod.nx` | E0103 module ambiguity |
| N06 | import a private function from another module | E0112 privacy |
| N07 | public function returns a private nominal type | E0115 privacy leak |
| N08 | packages A→B and B→A | E0120 package cycle |
| N09 | `let x: I32 = "text"` | E0201 type mismatch |
| N10 | `let x = None` | E0202 inference |
| N11 | `let xs = Vec::new()` with no expected type | E0202 inference |
| N12 | `let x: I32 = 2.5` | E0201 no numeric conversion |
| N13 | call `fn f(x: I32)` with two arguments | E0201 arity |
| N14 | generic `fn need<T: Show>(x:T)` called for non-Show type | E0210 trait missing |
| N15 | two overlapping `impl Trait for Type` | E0211 coherence |
| N16 | enum match omits a declared variant | E0220 non-exhaustive |
| N17 | const initializer calls filesystem read | E0230 const restriction |
| N18 | move String to `consume`, then use original | E0401 use-after-move |
| N19 | live immutable borrow and conflicting mutable borrow | E0402 aliasing |
| N20 | return a view of local String | E0410 escaping local borrow |
| N21 | return borrow with two possible source parameters | E0411 ambiguous elision |
| N22 | store `view(owner)` in owned struct | E0412 scoped view escape |
| N23 | use a field after moving it out of owner | E0401 partial move |
| N24 | dereference raw pointer outside unsafe | E0501 unsafe boundary |
| N25 | declare C ABI function taking `String` | E0502 invalid ABI type |
| N26 | NIDL resource without borrow/take/copy qualifier | E0503 ownership contract |
| N27 | `await` inside synchronous function | E0601 async context |
| N28 | call detached `spawn(future)` outside TaskScope | E0602 structured concurrency |
| N29 | transfer `LocalCell<T>` to worker thread | E0603 Send/Sync |
| N30 | save local reference in relocatable future across await | E0420 async borrow |
| N31 | move PinFuture after first poll | E0421 pinning |
| N32 | unknown compiler attribute `#[repr(unknown)]` | E0701 attribute |
| N33 | use async API without async profile | E0801 unsupported feature |
| N34 | silently discard a must-use Result | W0201 warning (error if warnings denied) |

Example complete sources for representative categories:

```nx
// E0401
fn bad_move() -> () {
    let value = String::from("owned")
    consume(value)
    print(value)
}
```

```nx
// E0402
fn bad_alias(mut value: String) -> () {
    let view = value.as_str()
    value.push_str("!")
    print(view)
}
```

```nx
// E0220
// enum Traffic { Red, Amber, Green }
fn bad_match(value: Traffic) -> I32 {
    match value { Traffic::Red => 1, Traffic::Green => 3 }
}
```

```nx
// E0501
fn bad_pointer(ptr: *const I32) -> I32 { *ptr }
```
