//! Capture-call ABI revision 1. These are correctness locations, not debug ranges.
use crate::{CodegenError, CodegenResult, ir, isa::TargetIsa};
use alloc::{format, vec::Vec};

/// Revision of the private capture-call contract.
pub const CAPTURE_ABI_REVISION: u32 = 1;

/// A typed capture source. Allocation replaces a virtual register with its exact location.
#[derive(Clone, Debug)]
pub enum CaptureOperand {
    /// Allocator-owned source, including values otherwise dead at the exit.
    Value {
        /// Register or allocated spillslot.
        reg: crate::machinst::Reg,
        /// Scalar source representation.
        ty: ir::Type,
    },
    /// Exact raw constant bits, requiring no machine materialization.
    Constant {
        /// Raw low bits.
        bits: u64,
        /// Scalar source representation.
        ty: ir::Type,
    },
}

/// Exact source location immediately before the capture call instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "enable-serde",
    derive(serde_derive::Serialize, serde_derive::Deserialize)
)]
pub enum CaptureLocation {
    /// Architectural register encoding, excluding reserved stack/frame/control registers.
    IntegerRegister(u8),
    /// Architectural floating-register encoding; read the low `ty.bytes()` bytes.
    FloatRegister(u8),
    /// Byte offset from the caller SP at the capture point.
    Stack(u32),
    /// Raw low bits; no machine location or instruction is required.
    Constant(u64),
}

/// One ordered, typed capture source after register allocation.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "enable-serde",
    derive(serde_derive::Serialize, serde_derive::Deserialize)
)]
pub struct CaptureValue {
    /// Scalar representation (I32, I64, F32 or F64).
    pub ty: ir::Type,
    /// Location at this site's capture point.
    pub location: CaptureLocation,
}

/// A finalized site owned by exactly one compiled code buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "enable-serde",
    derive(serde_derive::Serialize, serde_derive::Deserialize)
)]
pub struct CaptureSite {
    /// Opaque function-local site token; the producer must use a distinct SIG.
    pub signature: ir::SigRef,
    /// Offset after all operand moves, immediately before the indirect call.
    pub call_offset: u32,
    /// Return address immediately after that call, saved in LR or on the stack.
    pub return_offset: u32,
    /// Complete local frame extent from capture SP, excluding incoming arguments.
    pub frame_size: u32,
    /// Ordered payload sources. The context occupies the first integer argument register.
    pub values: Vec<CaptureValue>,
}

pub(crate) fn validate(function: &ir::Function, isa: &dyn TargetIsa) -> CodegenResult<()> {
    let mut seen = crate::HashSet::new();
    for block in function.layout.blocks() {
        for inst in function.layout.block_insts(block) {
            if function.dfg.insts[inst].opcode() != ir::Opcode::CaptureCall {
                continue;
            }
            let reject =
                |reason| CodegenError::Unsupported(format!("capture_call {inst}: {reason}"));
            if function.dfg.user_stack_map_entries(inst).is_some() {
                return Err(reject("capture is not a collecting call or a GC root map"));
            }
            let convention = isa.default_call_conv();
            if !matches!(
                (isa.name(), convention),
                (
                    "aarch64",
                    crate::isa::CallConv::AppleAarch64 | crate::isa::CallConv::SystemV
                ) | (
                    "x64",
                    crate::isa::CallConv::SystemV | crate::isa::CallConv::WindowsFastcall
                )
            ) {
                return Err(reject(
                    "capture ABI revision 1 requires AArch64 Apple/System V or x64 System V/Windows",
                ));
            }
            let ir::InstructionData::CallIndirect { sig_ref, .. } = function.dfg.insts[inst] else {
                unreachable!()
            };
            let sig = &function.dfg.signatures[sig_ref];
            let callee = function.dfg.inst_args(inst)[0];
            if function.dfg.value_type(callee) != ir::types::I64 {
                return Err(reject("callee must be an I64 address"));
            }
            if !seen.insert(sig_ref) {
                return Err(reject("SIG must identify exactly one capture site"));
            }
            if sig.call_conv != convention
                || sig
                    .params
                    .first()
                    .is_none_or(|p| p.value_type != ir::types::I64)
                || sig.params.iter().any(|p| {
                    p.purpose != ir::ArgumentPurpose::Normal
                        || p.extension != ir::ArgumentExtension::None
                        || !matches!(
                            p.value_type,
                            ir::types::I32 | ir::types::I64 | ir::types::F32 | ir::types::F64
                        )
                })
                || sig.returns.len() > 2
                || sig
                    .returns
                    .iter()
                    .any(|p| *p != ir::AbiParam::new(ir::types::I64))
            {
                return Err(reject(
                    "expected context I64, scalar capture sources and at most two I64 results",
                ));
            }
            if function.signature.call_conv != convention {
                return Err(reject("caller must use the target capture ABI"));
            }
        }
    }
    Ok(())
}
