<p align="center">
    <img src="./assets/icy.png" alt="snowflake" width="128">
</p>


<h2 align="center">
    <strong>
        Icy
    </strong>
</h2>

Icy is a pure functional programming language designed for scientific computing.

---

## Examples
> [!NOTE]
> Icy code on Codeberg uses Haskell highlighting, since Icy isn't supported by the highlighter; some colors may be off.\
> Locally, you can use [tree-sitter-icy](https://codeberg.org/eagely/tree-sitter-icy) for highlighting.

### Hello World
```hs
impure {
  print "Hello World";
};
```
> [!NOTE]
> Impure functions (functions with a side effect, like performing IO) are called actions in Icy.
> Icy separates pure code from impure code using `impure` blocks.
> Actions can only be defined and called from inside `impure` blocks.
> `print`, `println`, `readln` and `sleep` are examples of actions.

### isPrime
```hs
hasDivisor : Int -> Int -> Bool; -- optional
hasDivisor n d = if d * d > n then false
                 elif n % d == 0 then true
                 else hasDivisor n (d + 1);
isPrime n = (n > 1) & !(hasDivisor n 2);
```
Function signature declarations are optional, they are inferred by the type checker,
but you can explicitly declare them to document or constrain the types.
Icy has full global inference using the [Hindley&ndash;Milner type system](https://en.wikipedia.org/wiki/Hindley%E2%80%93Milner_type_system).


### N-Queens [`examples/nqueens.icy`](examples/nqueens.icy)
```hs
safe column queens = safeAt 1 column queens;
safeAt _ _ [] = true;
safeAt distance column (cons q qs) =
  if column == q then false
  elif column == q + distance then false
  elif column == q - distance then false
  else safeAt (distance + 1) column qs;

solve rows columns queens =
  if rows == 0 then [reverse queens]
  else concatMap
    (column ->
      if safe column queens
      then solve (rows - 1) columns (cons column queens)
      else [])
    (range 1 columns);

queens n = solve n n [];
```

---

## How to use

> [!IMPORTANT]
> Ensure you have [Rust](https://www.rust-lang.org/), [Cargo](https://crates.io/), [LLVM](https://llvm.org/) and [Boehm GC](https://www.hboehm.info/gc/) installed.

```sh
git clone https://codeberg.org/eagely/icy && cd icy && make install
```

After that:
```sh
icy --help
```

---

## License

Icy is licensed under the [MIT License](LICENSE).
