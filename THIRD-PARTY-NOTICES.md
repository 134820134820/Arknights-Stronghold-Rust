# Third-party notices

The Rust packages resolved in `Cargo.lock` retain their respective licenses. Run
`cargo metadata --locked --format-version 1` for package names, versions, license
identifiers and source manifest locations. The upstream simulator attribution is
in `UPSTREAM-NOTICE.md`.

## fdlibm

The sine, cosine and arctangent in `crates/model/src/math.rs` are a Rust port of the fdlibm 5.3
routines (`s_sin.c`, `s_cos.c`, `k_sin.c`, `k_cos.c`, `e_rem_pio2.c`, `s_atan.c`, `e_atan2.c`), whose
files carry the following notices:

> Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
>
> Developed at SunPro, a Sun Microsystems, Inc. business.
> Permission to use, copy, modify, and distribute this software is freely granted,
> provided that this notice is preserved.

> Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
>
> Developed at SunSoft, a Sun Microsystems, Inc. business.
> Permission to use, copy, modify, and distribute this software is freely granted,
> provided that this notice is preserved.
