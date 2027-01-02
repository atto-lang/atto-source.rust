// System V AMD64 main inherits argc and argv. No guest values are addresses.
// The bounded checked plan alphabet cannot inject assembler directives.
#[cfg(target_arch = "x86_64")]
pub fn emit(
    package: &str,
    symbol: &str,
    hash: &str,
    plan: Option<&str>,
) -> Result<Vec<u8>, String> {
    let (data, arg, launcher) = if let Some(plan) = plan {
        (
            format!(".Lplan: .asciz \"{plan}\"\n"),
            "    leaq .Lplan(%rip),%r9\n",
            "atto_native_launch_session",
        )
    } else {
        (String::new(), "", "atto_native_launch_buffer")
    };
    Ok(format!(
        r#".section .rodata
.Lpkg: .asciz "{package}"
.Lsymbol: .asciz "{symbol}"
.Ldigest: .asciz "{hash}"
{data}.text
.globl main
.type main,@function
main:
    leaq .Lpkg(%rip),%rdx
    leaq .Lsymbol(%rip),%rcx
    leaq .Ldigest(%rip),%r8
{arg}    jmp {launcher}@PLT
.size main,.-main
.section .note.GNU-stack,"",@progbits
"#
    )
    .into_bytes())
}

// AAPCS64 main inherits argc and argv in w0 and x1. Keep the original
// return address when tail-branching to the five-argument launcher.
#[cfg(target_arch = "aarch64")]
pub fn emit(
    package: &str,
    symbol: &str,
    hash: &str,
    plan: Option<&str>,
) -> Result<Vec<u8>, String> {
    if plan.is_some() {
        return Err("E_UNSUPPORTED_HOST".into());
    }
    Ok(format!(
        r#".section .rodata
.Lpkg: .asciz "{package}"
.Lsymbol: .asciz "{symbol}"
.Ldigest: .asciz "{hash}"
.text
.balign 4
.globl main
.type main,%function
main:
    adrp x2, .Lpkg
    add x2, x2, :lo12:.Lpkg
    adrp x3, .Lsymbol
    add x3, x3, :lo12:.Lsymbol
    adrp x4, .Ldigest
    add x4, x4, :lo12:.Ldigest
    b atto_native_launch_buffer
.size main,.-main
.section .note.GNU-stack,"",%progbits
"#
    )
    .into_bytes())
}
