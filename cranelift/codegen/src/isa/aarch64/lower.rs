//! Lowering rules for AArch64.
//!
//! TODO: opportunities for better code generation:
//!
//! - Smarter use of addressing modes. Recognize a+SCALE*b patterns. Recognize
//!   pre/post-index opportunities.
//!
//! - Floating-point immediates (FIMM instruction).

use crate::ir::Inst as IRInst;
use crate::ir::condcodes::{FloatCC, IntCC};
use crate::ir::{Opcode, Value};
use crate::isa::aarch64::AArch64Backend;
use crate::isa::aarch64::inst::*;
use crate::machinst::*;

pub mod isle;

//============================================================================
// Lowering: convert instruction inputs to forms that we can use.

fn get_as_extended_value(ctx: &mut Lower<Inst>, val: Value) -> Option<(Value, ExtendOp)> {
    let inputs = ctx.get_value_as_source_or_const(val);
    let (insn, n) = inputs.inst.as_inst()?;
    if n != 0 {
        return None;
    }
    let op = ctx.data(insn).opcode();
    let out_ty = ctx.output_ty(insn, 0);
    let out_bits = ty_bits(out_ty);

    // Is this a zero-extend or sign-extend and can we handle that with a register-mode operator?
    if op == Opcode::Uextend || op == Opcode::Sextend {
        let sign_extend = op == Opcode::Sextend;
        let inner_ty = ctx.input_ty(insn, 0);
        let inner_bits = ty_bits(inner_ty);
        assert!(inner_bits < out_bits);
        let extendop = match (sign_extend, inner_bits) {
            (true, 8) => ExtendOp::SXTB,
            (false, 8) => ExtendOp::UXTB,
            (true, 16) => ExtendOp::SXTH,
            (false, 16) => ExtendOp::UXTH,
            (true, 32) => ExtendOp::SXTW,
            (false, 32) => ExtendOp::UXTW,
            _ => unreachable!(),
        };
        return Some((ctx.input_as_value(insn, 0), extendop));
    }

    None
}

pub(crate) fn lower_condcode(cc: IntCC) -> Cond {
    match cc {
        IntCC::Equal => Cond::Eq,
        IntCC::NotEqual => Cond::Ne,
        IntCC::SignedGreaterThanOrEqual => Cond::Ge,
        IntCC::SignedGreaterThan => Cond::Gt,
        IntCC::SignedLessThanOrEqual => Cond::Le,
        IntCC::SignedLessThan => Cond::Lt,
        IntCC::UnsignedGreaterThanOrEqual => Cond::Hs,
        IntCC::UnsignedGreaterThan => Cond::Hi,
        IntCC::UnsignedLessThanOrEqual => Cond::Ls,
        IntCC::UnsignedLessThan => Cond::Lo,
    }
}

//=============================================================================
// Lowering-backend trait implementation.

impl LowerBackend for AArch64Backend {
    type MInst = Inst;

    fn lower(&self, ctx: &mut Lower<Inst>, ir_inst: IRInst) -> Option<InstOutput> {
        if ctx.data(ir_inst).opcode() == Opcode::CaptureCall {
            let crate::ir::InstructionData::CallIndirect { sig_ref, .. } = *ctx.data(ir_inst)
            else {
                unreachable!()
            };
            let args = ctx.dfg().inst_args(ir_inst).to_vec();
            let symbolic = ctx
                .get_value_as_source_or_const(args[0])
                .inst
                .as_inst()
                .and_then(|(inst, result)| match *ctx.data(inst) {
                    crate::ir::InstructionData::FuncAddr { func_ref, .. } if result == 0 => {
                        let function = &ctx.dfg().ext_funcs[func_ref];
                        (!function.patchable).then(|| function.name.clone())
                    }
                    _ => None,
                });
            let dest = if let Some(name) = symbolic {
                CaptureCallTarget::Direct(name)
            } else {
                CaptureCallTarget::Indirect(ctx.put_value_in_regs(args[0]).only_reg().unwrap())
            };
            let context = ctx.put_value_in_regs(args[1]).only_reg().unwrap();
            let mut values = alloc::vec::Vec::new();
            for &value in &args[2..] {
                let ty = ctx.dfg().value_type(value);
                values.push(
                    if let Some(bits) = ctx.get_value_as_source_or_const(value).constant {
                        CaptureOperand::Constant { bits, ty }
                    } else {
                        CaptureOperand::Value {
                            reg: ctx.put_value_in_regs(value).only_reg().unwrap(),
                            ty,
                        }
                    },
                );
            }
            let sig = ctx.sigs().abi_sig_for_sig_ref(sig_ref);
            let outputs = ctx.gen_call_output_from_sig_ref(sig_ref);
            let defs = ctx.gen_call_rets(sig, &outputs);
            let uses = smallvec::smallvec![CallArgPair {
                vreg: context,
                preg: xreg(0)
            }];
            let call = ctx.gen_call_info(sig, dest, uses, defs, None, false);
            ctx.emit(Inst::CaptureCall {
                info: alloc::boxed::Box::new(CaptureCallInfo {
                    signature: sig_ref,
                    call,
                    values,
                }),
            });
            return Some(outputs);
        }
        isle::lower(ctx, self, ir_inst)
    }

    fn lower_branch(
        &self,
        ctx: &mut Lower<Inst>,
        ir_inst: IRInst,
        targets: &[MachLabel],
    ) -> Option<()> {
        isle::lower_branch(ctx, self, ir_inst, targets)
    }

    fn maybe_pinned_reg(&self) -> Option<Reg> {
        Some(regs::pinned_reg())
    }
}
