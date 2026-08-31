# Icy Programming Language

Icy is a purely function, statically typed programming language built in Rust which compiles to LLVM.

Icy's design philosophy is reducing unnecessary clutter (like curly braces, parentheses, `::`, etc.) while keeping everything readable.

## Functions

- Since Icy is an ML-adjacent functional programming languages, functions will be familiar to people coming from those languages:
- Application can be done either by juxtaposition or by `.` member access
- Partial application and lazy evaluation work as expected

### Hello World
```hs
print "Hello World"
```

### isPrime
```hs
isPrime : Int Int; -- Optional declaration, the type of this function could have been inferred by the type checker instead
    | 2..3 = true
    | -inf..1 = false -- -inf..1 is possible because ranges are lazy
    | n = all (2..(isqrt n), f -> n % f != 0)
```
---

## Variables

- Variables require **no declaration keyword**.  
- They behave like **zero-argument functions** and can alias literals or other functions.  
- Variables can also partially apply functions.

```hs
foo = 3
sum = sum3

-- Partial application
add x y = x + y
add1 = add 1
add1 3 -- outputs 4
```

---

## If-Then-Else

- No parentheses are required.  
- `then` is mandatory.  
- `elif` can be used for else-if conditions.

```hs
twoIfOneElseFour x = if x == 1 then 2 else 4

if cond1 then 1 elif cond2 then 3 else 2
```

---
