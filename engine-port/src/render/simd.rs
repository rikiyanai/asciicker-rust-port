//! Hot loops, compiled for the vector instructions that the processor has.

/// Define a function that runs compiled for AVX2 where the processor has it.
///
/// Results are the same with and without: nothing is fused or reordered. Only what is inlined
/// into the function gains from it, so its helpers are `#[inline(always)]`.
macro_rules! vectorized {
    ($(#[$meta:meta])* $vis:vis fn $name:ident($($arg:ident: $ty:ty),* $(,)?) $body:block) => {
        $(#[$meta])*
        $vis fn $name($($arg: $ty),*) {
            #[inline(always)]
            fn run($($arg: $ty),*) $body

            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2")]
                fn run_avx2($($arg: $ty),*) {
                    run($($arg),*)
                }
                if std::arch::is_x86_feature_detected!("avx2") {
                    // SAFETY: the processor has AVX2.
                    return unsafe { run_avx2($($arg),*) };
                }
            }
            run($($arg),*)
        }
    };
}

pub(crate) use vectorized;
