//! Method IR data model (JRX-M3-006).
//!
//! A stackless, non-SSA intermediate representation. Every value and
//! terminator carries a [`SourceMapping`] back to the originating
//! bytecode instruction (Exit Criterion 1); SSA adds Phi values later
//! (JRX-M3-007). IR nodes live in flat arenas addressed by dense
//! [`ValueId`]s — no Rc/RefCell graph (frozen plan decision 5).

use std::collections::BTreeMap;

use serde::Serialize;

use super::cfg::{BasicBlockId, ControlFlowGraph};
use crate::classfile::constant_pool::ConstantPoolIndex;
use crate::semantic::effect::{FieldAccess, MethodInvocation};
use crate::semantic::types::verification_type::{ObjectType, VerificationType};

/// Dense IR value handle (arena index).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct ValueId(pub u32);

/// Traceability link from an IR node to its originating bytecode
/// instruction (JRX-M3-006 §14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SourceMapping {
    /// Offset of the instruction inside Code.
    pub bytecode_offset: u32,
    /// Index into the decoded instruction stream.
    pub instruction_index: u32,
}

/// Loadable constant materialized by the IR.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum IrConstant {
    /// `bipush`/`sipush`/`iconst_*`/integer `ldc`.
    Int(i32),
    /// `lconst_*`/long `ldc`.
    Long(i64),
    /// `fconst_*`/float `ldc`.
    Float(f32),
    /// `dconst_*`/double `ldc2_w`.
    Double(f64),
    /// `aconst_null`.
    Null,
    /// String / Class / MethodType / MethodHandle / Dynamic constants
    /// keep their constant pool reference for M4 consumption.
    Reference(ConstantPoolIndex),
}

/// Invocation flavor (JVMS 6.5 invoke*).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum InvokeKind {
    /// `invokevirtual`.
    Virtual,
    /// `invokespecial`.
    Special,
    /// `invokestatic`.
    Static,
    /// `invokeinterface`.
    Interface,
    /// `invokedynamic` (bootstrap methods are never executed).
    Dynamic,
}

/// Field access flavor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FieldAccessKind {
    /// `getfield`.
    Get,
    /// `putfield`.
    Put,
    /// `getstatic`.
    GetStatic,
    /// `putstatic`.
    PutStatic,
}

/// Array operation flavor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ArrayOpKind {
    /// `*aload`/`*astore`-family element access with element type.
    Access {
        /// Whether the operation stores into the array.
        store: bool,
        /// Element verification type.
        element: VerificationType,
    },
    /// `arraylength`.
    Length,
    /// `newarray` primitive creation.
    NewPrimitive {
        /// Primitive array element type.
        element: VerificationType,
        /// The `atype` operand (JVMS 6.5 `newarray`): 4 boolean, 5 char,
        /// 6 float, 7 double, 8 byte, 9 short, 10 int.
        ///
        /// `element` is a *verification* type, where boolean/byte/char/short
        /// all collapse to `Integer` (JRX-M2-005 §3.2) - correct for the
        /// verifier, but it cannot spell `new byte[n]`, which prints `int`
        /// and then fails to assign. The operand is the only exact evidence
        /// of the width the source wrote, so it travels with the node.
        atype: u8,
    },
    /// `anewarray` reference creation.
    NewReference {
        /// Element verification type.
        element: VerificationType,
    },
    /// `multianewarray`.
    NewMulti {
        /// Full array type.
        array_type: VerificationType,
        /// Dimension count from the operand.
        dimensions: u8,
    },
}

/// Value-producing or side-effecting IR node (JRX-M3-006 §7).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum IrOperation {
    /// Constant materialization (ldc family, bipush/sipush, aconst_null).
    Constant(IrConstant),
    /// Local variable read (non-SSA variable model, §8).
    LocalLoad {
        /// Slot index.
        index: u16,
    },
    /// Local variable write: consumes the value.
    LocalStore {
        /// Slot index.
        index: u16,
        /// Stored value.
        value: ValueId,
    },
    /// `iinc` fused read-increment-write producing a new value.
    Increment {
        /// Slot index.
        index: u16,
        /// Current value being incremented.
        current: ValueId,
        /// Constant delta.
        delta: i64,
    },
    /// Stack-algebra operation with explicit producer inputs: covers
    /// arithmetic, conversions, comparisons, stack dups (alias),
    /// type checks and monitor enters/exits.
    Algebraic {
        /// Raw opcode for exact recovery.
        opcode: u8,
        /// Mnemonic for diagnostics.
        mnemonic: &'static str,
        /// Consumed values in pop order (top last).
        inputs: Vec<ValueId>,
        /// Produced values in push order (bottom to top).
        outputs: Vec<ValueId>,
    },
    /// Field read/write resolved through the constant pool.
    Field {
        /// Access flavor.
        kind: FieldAccessKind,
        /// Resolved field facts.
        access: FieldAccess,
        /// Consumed values (receiver + objectref for stores).
        inputs: Vec<ValueId>,
    },
    /// Method invocation (never executed).
    Call {
        /// Invocation flavor.
        kind: InvokeKind,
        /// Resolved call-site facts.
        site: MethodInvocation,
        /// Consumed values: receiver then arguments (top last).
        inputs: Vec<ValueId>,
    },
    /// Array access/length/creation.
    Array {
        /// Array flavor.
        kind: ArrayOpKind,
        /// Consumed values (array, index, value...).
        inputs: Vec<ValueId>,
    },
    /// `new` object allocation: produces the uninitialized reference.
    ObjectCreation {
        /// Allocated class.
        allocated: ObjectType,
        /// Uninitialized object type carried by the value.
        carried: VerificationType,
    },
    /// Phi node introduced by the SSA construction (JRX-M3-007).
    Phi {
        /// Incoming (predecessor block, value) pairs in CFG edge order.
        incoming: Vec<(BasicBlockId, ValueId)>,
    },
    /// Exception flow node: handler entry parameter or `athrow` payload.
    ExceptionFlow {
        /// Whether this is a handler-parameter value.
        handler_param: bool,
        /// Caught type; `None` until resolvable.
        catch_type: Option<VerificationType>,
    },
    /// Value entering a block from outside the block's lifted producers
    /// (stack incoming at join points / initial parameters). Replaced by
    /// Phi nodes in the SSA stage (JRX-M3-007) for joined locals/stack.
    BlockParam {
        /// Owning block.
        block: BasicBlockId,
        /// Which incoming position this parameter stands for.
        which: BlockParamSource,
    },
}

/// Incoming position of a block parameter value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum BlockParamSource {
    /// Stack slot by depth index (0 = bottom).
    Stack(u32),
    /// Local variable slot.
    Local(u16),
}

/// One IR instruction: an operation plus its source and produced types.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IrValue {
    /// Dense id.
    pub id: ValueId,
    /// The operation node.
    pub operation: IrOperation,
    /// Verification type of the primary produced value, when the
    /// operation produces one.
    pub result_type: Option<VerificationType>,
    /// Originating bytecode instruction.
    pub source: SourceMapping,
}

/// Terminal kind in IR view (JRX-M3-006 §9).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum IrTerminator {
    /// Conditional branch on stack value(s).
    Branch {
        /// Consumed condition values (one for `if*`, two for `if_*cmp*`).
        condition: Vec<ValueId>,
        /// Branch target block.
        target: BasicBlockId,
        /// Fall-through block.
        fall_through: BasicBlockId,
    },
    /// Unconditional jump.
    Jump {
        /// Target block.
        target: BasicBlockId,
    },
    /// Switch with selector value and offset-ordered case targets.
    Switch {
        /// Selector value (int).
        selector: ValueId,
        /// Default block.
        default: BasicBlockId,
        /// Case targets in case-value order (aligned with the operand's
        /// jump table; `None` when a target was invalid).
        cases: Vec<Option<BasicBlockId>>,
    },
    /// Method return, carrying the value for non-void descriptors.
    Return {
        /// Returned value for typed descriptors.
        value: Option<ValueId>,
    },
    /// `athrow`.
    Throw {
        /// Thrown exception reference.
        value: ValueId,
    },
    /// Block could not be lifted safely (JRX-M3-006 §15).
    Unlifted,
}

/// Lifting state of one block (JRX-M3-006 §15 IR 构建状态).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Lifted {
    /// Block fully lifted.
    Lifted,
    /// Block unsupported: partially built, semantics not fabricated.
    Unsupported {
        /// Human-readable capability boundary.
        reason: String,
    },
}

/// One IR basic block mirroring the CFG block.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IrBlock {
    /// Corresponding CFG block.
    pub id: BasicBlockId,
    /// Lifting state.
    pub lifted: Lifted,
    /// Produced operations in program order.
    pub operations: Vec<ValueId>,
    /// Terminator.
    pub terminator: IrTerminator,
    /// Source of the terminating instruction, when lifted.
    pub terminator_source: Option<SourceMapping>,
    /// Producer ids of the incoming operand stack (bottom to top).
    pub stack_in: Vec<ValueId>,
    /// Producer ids of the outgoing operand stack (bottom to top).
    pub stack_out: Vec<ValueId>,
    /// Live-in local slots mapped to producer ids.
    pub locals_in: BTreeMap<u16, ValueId>,
    /// Live-out local slots mapped to producer ids.
    pub locals_out: BTreeMap<u16, ValueId>,
}

/// Complete stackless method IR (JRX-M3-006 §4).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MethodIR {
    /// Borrowed-shape CFG copy kept adjacent to the IR for consumers.
    pub cfg: ControlFlowGraph,
    /// Value arena.
    pub values: Vec<IrValue>,
    /// IR blocks in offset order.
    pub blocks: Vec<IrBlock>,
    /// Declared return type of the method descriptor (`None` = void).
    pub return_type: Option<VerificationType>,
}

impl MethodIR {
    /// Value lookup.
    pub fn value(&self, id: ValueId) -> Option<&IrValue> {
        self.values.get(id.0 as usize)
    }

    /// IR block lookup by CFG id.
    pub fn block(&self, id: BasicBlockId) -> Option<&IrBlock> {
        self.blocks.iter().find(|b| b.id == id)
    }

    /// Whether every block lifted successfully.
    pub fn fully_lifted(&self) -> bool {
        self.blocks
            .iter()
            .all(|b| matches!(b.lifted, Lifted::Lifted))
    }
}
