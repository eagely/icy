# Icy Programming Language

Icy is a purely functional, interpreted programming language designed to minimize unnecessary syntax.
Not all features are fully implemented yet, but they are planned for the 1.0 release.

---

## Comments

Icy follows **Haskell-style comments**:

```hs
-- Single-line comment

{-
    Multi-line comment
-}

{-
    -- Nested comment
-}

{-
    {-
        Nested multi-line comment
    -}
-}
```

---

## Functions

- **Function declarations are optional.**  
  - You can declare a function with a name and type signature.  
  - Or you can skip the declaration entirely and just write the function body.  
- Type signatures themselves are optional; Icy can infer types automatically.  
- Functions are applied **left-associatively**.  
- Parentheses are **optional**, used only for precedence.  
- Functions are **lazily evaluated** and support **partial application**.

### Examples

```hs
-- Function with optional declaration and type signature
sum3 int int int int
sum3 a b c = a + b + c

-- Direct function definition, types are inferred
sub a b = a - b

-- Partial application
foo x y z = x + y + z
bar y = foo 1 (y * 2)
bar 3 4 -- outputs 11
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
