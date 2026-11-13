<p align="center">
    <img src="./assets/icy.png" alt="snowflake" width="128">
</p>


<h2 align="center">
    <strong>
        Icy
    </strong>
</h2>

Icy is a purely functional programming language built in Rust which compiles to LLVM.

---

### Hello World
```hs
print "Hello World"
```

### isPrime
```hs
hasDivisor n d = if d * d > n then false
                 elif n % d == 0 then true
                 else hasDivisor n (d + 1);
isPrime n = (n > 1) & !(hasDivisor n 2);
println (if isPrime 2147483647 then "prime" else "not prime");
```

---

### How to use

> [!IMPORTANT]
> Ensure you have [Rust](https://www.rust-lang.org/), [Cargo](https://crates.io/) and [LLVM](https://llvm.org/) installed.

```console
git clone https://codeberg.org/eagely/icy && cd icy
```

Run a file immediately:
```console
cargo run -- <FILE> --run
```

More info:
```console
cargo run -- --help
```

Optionally, you can add the icy compiler to your path:
```
cargo build --release && export PATH="$PWD/target/release:$PATH"
```

After that:
```
icy --help
```
