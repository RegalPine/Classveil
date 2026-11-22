//! Semantic registry for all standard opcodes (JRX-M2-002 §3–4, §16).
//!
//! Covers every standard opcode 0x00–0xC9 from the M1 registry; reserved
//! encodings have no semantic definition. Legacy jsr/jsr_w/ret are
//! modeled (category Subroutine) but flagged unsupported for evaluation
//! (frozen M2 decision 3). Version contracts follow JVMS: invokedynamic
//! requires major >= 51; jsr/jsr_w/ret must not appear at major >= 51.

use serde::Serialize;

/// Primary semantic category (JRX-M2-002 §3.2, INS-01..INS-19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum InstructionCategory {
    /// INS-01 constant loading
    ConstantLoading,
    /// INS-02 local variable access
    LocalVariableAccess,
    /// INS-03 array access
    ArrayAccess,
    /// INS-04 stack manipulation
    StackManipulation,
    /// INS-05 arithmetic
    Arithmetic,
    /// INS-06 numeric conversion
    NumericConversion,
    /// INS-07 comparison
    Comparison,
    /// INS-08 conditional branch
    ConditionalBranch,
    /// INS-09 unconditional branch / switch
    UnconditionalBranch,
    /// INS-10 legacy subroutine
    Subroutine,
    /// INS-11 method invocation
    MethodInvocation,
    /// INS-12 object creation
    ObjectCreation,
    /// INS-13 object manipulation
    ObjectManipulation,
    /// INS-14 field access
    FieldAccess,
    /// INS-15 type checking
    TypeChecking,
    /// INS-16 monitor
    Monitor,
    /// INS-17 return
    Return,
    /// INS-18 exception
    Exception,
    /// INS-19 extended / special
    Extended,
}

/// How the operand participates in semantics (JRX-M2-002 §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum OperandKind {
    /// No operands.
    None,
    /// Numeric immediate (bipush/sipush).
    Immediate,
    /// Local variable index (load/store/iinc).
    LocalIndex,
    /// Relative branch offset.
    BranchOffset,
    /// Constant pool loadable constant (ldc family).
    LoadableConstant,
    /// Fieldref (get/put static/field).
    FieldRef,
    /// Methodref (invokevirtual/special/static).
    MethodRef,
    /// InterfaceMethodref + count + zero (invokeinterface).
    InterfaceMethodRef,
    /// InvokeDynamic call site + zero (invokedynamic).
    DynamicCallSite,
    /// Class entry (new/anewarray/checkcast/instanceof).
    ClassType,
    /// Primitive array type code (newarray).
    PrimitiveArrayType,
    /// Array class entry + dimensions (multianewarray).
    MultiArrayType,
    /// Switch padding + table/pairs.
    SwitchTable,
    /// wide prefix: semantics delegate to the modified opcode.
    WideModified,
}

/// Stack contract resolution rule (JRX-M2-002 §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum StackRule {
    /// Fixed input/output types.
    Fixed,
    /// Field/method descriptor resolves the types.
    DescriptorDriven,
    /// Result type depends on operand or input types.
    TypeDependent,
    /// Rearranges existing stack values (category constrained).
    Permutation,
    /// Dedicated semantic handler (wide, legacy subroutines).
    Custom,
}

/// Local variable access kind (JRX-M2-002 §4.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LocalAccessKind {
    /// No local access.
    None,
    /// Reads a local.
    Read,
    /// Writes a local.
    Write,
    /// Reads and writes (iinc).
    ReadWrite,
}

/// Control transfer category (JRX-M2-002 §4.5); no CFG is built here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ControlContract {
    /// Falls through to the next instruction.
    FallThrough,
    /// Branch target plus fall-through.
    ConditionalBranch,
    /// Branch target only.
    UnconditionalBranch,
    /// Multiple targets plus default.
    Switch,
    /// Method exit.
    Return,
    /// No normal successor (athrow).
    Throw,
    /// Legacy subroutine call/return.
    Subroutine,
}

/// Exception transfer category (JRX-M2-002 §4.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ExceptionContract {
    /// Cannot transfer to a handler.
    NoExceptionalTransfer,
    /// May transfer to an applicable handler.
    MayTransferToHandler,
    /// Always transfers exceptionally (athrow).
    UnconditionalExceptionalTransfer,
    /// Instruction-specific rules (invokespecial init, invokedynamic).
    InstructionSpecific,
}

/// Version applicability (JRX-M2-002 §4.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct VersionContract {
    /// First major version defining the instruction.
    pub minimum_major: u16,
    /// Last major version allowing it, when restricted.
    pub maximum_major: Option<u16>,
}

/// Complete semantic definition of one opcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct InstructionSemanticDefinition {
    /// Raw opcode byte.
    pub opcode: u8,
    /// JVM mnemonic (same source as M1 registry).
    pub mnemonic: &'static str,
    /// Primary category.
    pub category: InstructionCategory,
    /// Operand semantics.
    pub operand: OperandKind,
    /// Stack contract rule.
    pub stack_rule: StackRule,
    /// Local variable access.
    pub local_access: LocalAccessKind,
    /// Control transfer category.
    pub control: ControlContract,
    /// Exception transfer category.
    pub exception: ExceptionContract,
    /// Version applicability.
    pub version: VersionContract,
    /// Legacy semantics the tool does not evaluate (jsr/jsr_w/ret).
    pub legacy_unsupported: bool,
}

use ControlContract::{
    ConditionalBranch, FallThrough, Return, Subroutine, Switch, Throw, UnconditionalBranch,
};
use ExceptionContract::{
    InstructionSpecific, MayTransferToHandler, NoExceptionalTransfer,
    UnconditionalExceptionalTransfer,
};
use InstructionCategory::{
    Arithmetic, ArrayAccess, Comparison, ConditionalBranch as ConditionalBranchCategory,
    ConstantLoading, Exception, Extended, FieldAccess, LocalVariableAccess, MethodInvocation,
    Monitor, NumericConversion, ObjectCreation, Return as ReturnCategory, StackManipulation,
    Subroutine as SubroutineCategory, TypeChecking,
    UnconditionalBranch as UnconditionalBranchCategory,
};
use LocalAccessKind::{None as NoLocal, Read, ReadWrite, Write};
use OperandKind::{
    BranchOffset, ClassType, DynamicCallSite, FieldRef, Immediate, InterfaceMethodRef,
    LoadableConstant, LocalIndex, MethodRef, MultiArrayType, None as NoOperand, PrimitiveArrayType,
    SwitchTable, WideModified,
};
use StackRule::{Custom, DescriptorDriven, Fixed, Permutation, TypeDependent};

#[allow(clippy::too_many_arguments)] // flat table constructor, one field per contract
const fn def(
    opcode: u8,
    mnemonic: &'static str,
    category: InstructionCategory,
    operand: OperandKind,
    stack_rule: StackRule,
    local_access: LocalAccessKind,
    control: ControlContract,
    exception: ExceptionContract,
) -> InstructionSemanticDefinition {
    InstructionSemanticDefinition {
        opcode,
        mnemonic,
        category,
        operand,
        stack_rule,
        local_access,
        control,
        exception,
        version: VersionContract {
            minimum_major: 45,
            maximum_major: None,
        },
        legacy_unsupported: false,
    }
}

/// Constant-loading family helper.
const fn constant(opcode: u8, mnemonic: &'static str) -> InstructionSemanticDefinition {
    def(
        opcode,
        mnemonic,
        ConstantLoading,
        NoOperand,
        Fixed,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    )
}

/// Local load family helper.
const fn load(
    opcode: u8,
    mnemonic: &'static str,
    operand: OperandKind,
) -> InstructionSemanticDefinition {
    def(
        opcode,
        mnemonic,
        LocalVariableAccess,
        operand,
        Fixed,
        Read,
        FallThrough,
        NoExceptionalTransfer,
    )
}

/// Local store family helper.
const fn store(
    opcode: u8,
    mnemonic: &'static str,
    operand: OperandKind,
) -> InstructionSemanticDefinition {
    def(
        opcode,
        mnemonic,
        LocalVariableAccess,
        operand,
        Fixed,
        Write,
        FallThrough,
        NoExceptionalTransfer,
    )
}

/// Array load/store helper (may throw NPE/AIOOBE/ArrayStoreException).
const fn array_op(opcode: u8, mnemonic: &'static str) -> InstructionSemanticDefinition {
    def(
        opcode,
        mnemonic,
        ArrayAccess,
        NoOperand,
        Fixed,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    )
}

/// Binary/unary arithmetic helper; `throws` marks integer div/rem.
const fn arithmetic(
    opcode: u8,
    mnemonic: &'static str,
    throws: bool,
) -> InstructionSemanticDefinition {
    def(
        opcode,
        mnemonic,
        Arithmetic,
        NoOperand,
        Fixed,
        NoLocal,
        FallThrough,
        if throws {
            MayTransferToHandler
        } else {
            NoExceptionalTransfer
        },
    )
}

/// Numeric conversion helper.
const fn conversion(opcode: u8, mnemonic: &'static str) -> InstructionSemanticDefinition {
    def(
        opcode,
        mnemonic,
        NumericConversion,
        NoOperand,
        Fixed,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    )
}

/// Conditional branch helper.
const fn cond_branch(opcode: u8, mnemonic: &'static str) -> InstructionSemanticDefinition {
    def(
        opcode,
        mnemonic,
        ConditionalBranchCategory,
        BranchOffset,
        Fixed,
        NoLocal,
        ConditionalBranch,
        NoExceptionalTransfer,
    )
}

/// Return helper.
const fn ret(opcode: u8, mnemonic: &'static str) -> InstructionSemanticDefinition {
    def(
        opcode,
        mnemonic,
        ReturnCategory,
        NoOperand,
        Fixed,
        NoLocal,
        Return,
        NoExceptionalTransfer,
    )
}

/// Stack permutation helper.
const fn permutation(opcode: u8, mnemonic: &'static str) -> InstructionSemanticDefinition {
    def(
        opcode,
        mnemonic,
        StackManipulation,
        NoOperand,
        Permutation,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    )
}

/// All standard opcode semantic definitions in opcode order.
pub static DEFINITIONS: &[InstructionSemanticDefinition] = &[
    def(
        0x00,
        "nop",
        Extended,
        NoOperand,
        Fixed,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    ),
    constant(0x01, "aconst_null"),
    constant(0x02, "iconst_m1"),
    constant(0x03, "iconst_0"),
    constant(0x04, "iconst_1"),
    constant(0x05, "iconst_2"),
    constant(0x06, "iconst_3"),
    constant(0x07, "iconst_4"),
    constant(0x08, "iconst_5"),
    constant(0x09, "lconst_0"),
    constant(0x0A, "lconst_1"),
    constant(0x0B, "fconst_0"),
    constant(0x0C, "fconst_1"),
    constant(0x0D, "fconst_2"),
    constant(0x0E, "dconst_0"),
    constant(0x0F, "dconst_1"),
    def(
        0x10,
        "bipush",
        ConstantLoading,
        Immediate,
        Fixed,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    ),
    def(
        0x11,
        "sipush",
        ConstantLoading,
        Immediate,
        Fixed,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    ),
    def(
        0x12,
        "ldc",
        ConstantLoading,
        LoadableConstant,
        TypeDependent,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    ),
    def(
        0x13,
        "ldc_w",
        ConstantLoading,
        LoadableConstant,
        TypeDependent,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    ),
    def(
        0x14,
        "ldc2_w",
        ConstantLoading,
        LoadableConstant,
        TypeDependent,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    ),
    load(0x15, "iload", LocalIndex),
    load(0x16, "lload", LocalIndex),
    load(0x17, "fload", LocalIndex),
    load(0x18, "dload", LocalIndex),
    load(0x19, "aload", LocalIndex),
    load(0x1A, "iload_0", NoOperand),
    load(0x1B, "iload_1", NoOperand),
    load(0x1C, "iload_2", NoOperand),
    load(0x1D, "iload_3", NoOperand),
    load(0x1E, "lload_0", NoOperand),
    load(0x1F, "lload_1", NoOperand),
    load(0x20, "lload_2", NoOperand),
    load(0x21, "lload_3", NoOperand),
    load(0x22, "fload_0", NoOperand),
    load(0x23, "fload_1", NoOperand),
    load(0x24, "fload_2", NoOperand),
    load(0x25, "fload_3", NoOperand),
    load(0x26, "dload_0", NoOperand),
    load(0x27, "dload_1", NoOperand),
    load(0x28, "dload_2", NoOperand),
    load(0x29, "dload_3", NoOperand),
    load(0x2A, "aload_0", NoOperand),
    load(0x2B, "aload_1", NoOperand),
    load(0x2C, "aload_2", NoOperand),
    load(0x2D, "aload_3", NoOperand),
    array_op(0x2E, "iaload"),
    array_op(0x2F, "laload"),
    array_op(0x30, "faload"),
    array_op(0x31, "daload"),
    def(
        0x32,
        "aaload",
        ArrayAccess,
        NoOperand,
        TypeDependent,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    array_op(0x33, "baload"),
    array_op(0x34, "caload"),
    array_op(0x35, "saload"),
    store(0x36, "istore", LocalIndex),
    store(0x37, "lstore", LocalIndex),
    store(0x38, "fstore", LocalIndex),
    store(0x39, "dstore", LocalIndex),
    store(0x3A, "astore", LocalIndex),
    store(0x3B, "istore_0", NoOperand),
    store(0x3C, "istore_1", NoOperand),
    store(0x3D, "istore_2", NoOperand),
    store(0x3E, "istore_3", NoOperand),
    store(0x3F, "lstore_0", NoOperand),
    store(0x40, "lstore_1", NoOperand),
    store(0x41, "lstore_2", NoOperand),
    store(0x42, "lstore_3", NoOperand),
    store(0x43, "fstore_0", NoOperand),
    store(0x44, "fstore_1", NoOperand),
    store(0x45, "fstore_2", NoOperand),
    store(0x46, "fstore_3", NoOperand),
    store(0x47, "dstore_0", NoOperand),
    store(0x48, "dstore_1", NoOperand),
    store(0x49, "dstore_2", NoOperand),
    store(0x4A, "dstore_3", NoOperand),
    store(0x4B, "astore_0", NoOperand),
    store(0x4C, "astore_1", NoOperand),
    store(0x4D, "astore_2", NoOperand),
    store(0x4E, "astore_3", NoOperand),
    array_op(0x4F, "iastore"),
    array_op(0x50, "lastore"),
    array_op(0x51, "fastore"),
    array_op(0x52, "dastore"),
    def(
        0x53,
        "aastore",
        ArrayAccess,
        NoOperand,
        TypeDependent,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    array_op(0x54, "bastore"),
    array_op(0x55, "castore"),
    array_op(0x56, "sastore"),
    permutation(0x57, "pop"),
    permutation(0x58, "pop2"),
    permutation(0x59, "dup"),
    permutation(0x5A, "dup_x1"),
    permutation(0x5B, "dup_x2"),
    permutation(0x5C, "dup2"),
    permutation(0x5D, "dup2_x1"),
    permutation(0x5E, "dup2_x2"),
    permutation(0x5F, "swap"),
    arithmetic(0x60, "iadd", false),
    arithmetic(0x61, "ladd", false),
    arithmetic(0x62, "fadd", false),
    arithmetic(0x63, "dadd", false),
    arithmetic(0x64, "isub", false),
    arithmetic(0x65, "lsub", false),
    arithmetic(0x66, "fsub", false),
    arithmetic(0x67, "dsub", false),
    arithmetic(0x68, "imul", false),
    arithmetic(0x69, "lmul", false),
    arithmetic(0x6A, "fmul", false),
    arithmetic(0x6B, "dmul", false),
    arithmetic(0x6C, "idiv", true),
    arithmetic(0x6D, "ldiv", true),
    arithmetic(0x6E, "fdiv", false),
    arithmetic(0x6F, "ddiv", false),
    arithmetic(0x70, "irem", true),
    arithmetic(0x71, "lrem", true),
    arithmetic(0x72, "frem", false),
    arithmetic(0x73, "drem", false),
    arithmetic(0x74, "ineg", false),
    arithmetic(0x75, "lneg", false),
    arithmetic(0x76, "fneg", false),
    arithmetic(0x77, "dneg", false),
    arithmetic(0x78, "ishl", false),
    arithmetic(0x79, "lshl", false),
    arithmetic(0x7A, "ishr", false),
    arithmetic(0x7B, "lshr", false),
    arithmetic(0x7C, "iushr", false),
    arithmetic(0x7D, "lushr", false),
    arithmetic(0x7E, "iand", false),
    arithmetic(0x7F, "land", false),
    arithmetic(0x80, "ior", false),
    arithmetic(0x81, "lor", false),
    arithmetic(0x82, "ixor", false),
    arithmetic(0x83, "lxor", false),
    def(
        0x84,
        "iinc",
        LocalVariableAccess,
        LocalIndex,
        Fixed,
        ReadWrite,
        FallThrough,
        NoExceptionalTransfer,
    ),
    conversion(0x85, "i2l"),
    conversion(0x86, "i2f"),
    conversion(0x87, "i2d"),
    conversion(0x88, "l2i"),
    conversion(0x89, "l2f"),
    conversion(0x8A, "l2d"),
    conversion(0x8B, "f2i"),
    conversion(0x8C, "f2l"),
    conversion(0x8D, "f2d"),
    conversion(0x8E, "d2i"),
    conversion(0x8F, "d2l"),
    conversion(0x90, "d2f"),
    conversion(0x91, "i2b"),
    conversion(0x92, "i2c"),
    conversion(0x93, "i2s"),
    def(
        0x94,
        "lcmp",
        Comparison,
        NoOperand,
        Fixed,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    ),
    def(
        0x95,
        "fcmpl",
        Comparison,
        NoOperand,
        Fixed,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    ),
    def(
        0x96,
        "fcmpg",
        Comparison,
        NoOperand,
        Fixed,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    ),
    def(
        0x97,
        "dcmpl",
        Comparison,
        NoOperand,
        Fixed,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    ),
    def(
        0x98,
        "dcmpg",
        Comparison,
        NoOperand,
        Fixed,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    ),
    cond_branch(0x99, "ifeq"),
    cond_branch(0x9A, "ifne"),
    cond_branch(0x9B, "iflt"),
    cond_branch(0x9C, "ifge"),
    cond_branch(0x9D, "ifgt"),
    cond_branch(0x9E, "ifle"),
    cond_branch(0x9F, "if_icmpeq"),
    cond_branch(0xA0, "if_icmpne"),
    cond_branch(0xA1, "if_icmplt"),
    cond_branch(0xA2, "if_icmpge"),
    cond_branch(0xA3, "if_icmpgt"),
    cond_branch(0xA4, "if_icmple"),
    cond_branch(0xA5, "if_acmpeq"),
    cond_branch(0xA6, "if_acmpne"),
    def(
        0xA7,
        "goto",
        UnconditionalBranchCategory,
        BranchOffset,
        Fixed,
        NoLocal,
        UnconditionalBranch,
        NoExceptionalTransfer,
    ),
    InstructionSemanticDefinition {
        opcode: 0xA8,
        mnemonic: "jsr",
        category: SubroutineCategory,
        operand: BranchOffset,
        stack_rule: Custom,
        local_access: NoLocal,
        control: Subroutine,
        exception: NoExceptionalTransfer,
        version: VersionContract {
            minimum_major: 45,
            maximum_major: Some(50),
        },
        legacy_unsupported: true,
    },
    InstructionSemanticDefinition {
        opcode: 0xA9,
        mnemonic: "ret",
        category: SubroutineCategory,
        operand: LocalIndex,
        stack_rule: Custom,
        local_access: Read,
        control: Subroutine,
        exception: NoExceptionalTransfer,
        version: VersionContract {
            minimum_major: 45,
            maximum_major: Some(50),
        },
        legacy_unsupported: true,
    },
    def(
        0xAA,
        "tableswitch",
        UnconditionalBranchCategory,
        SwitchTable,
        Fixed,
        NoLocal,
        Switch,
        NoExceptionalTransfer,
    ),
    def(
        0xAB,
        "lookupswitch",
        UnconditionalBranchCategory,
        SwitchTable,
        Fixed,
        NoLocal,
        Switch,
        NoExceptionalTransfer,
    ),
    ret(0xAC, "ireturn"),
    ret(0xAD, "lreturn"),
    ret(0xAE, "freturn"),
    ret(0xAF, "dreturn"),
    ret(0xB0, "areturn"),
    ret(0xB1, "return"),
    def(
        0xB2,
        "getstatic",
        FieldAccess,
        FieldRef,
        DescriptorDriven,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    def(
        0xB3,
        "putstatic",
        FieldAccess,
        FieldRef,
        DescriptorDriven,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    def(
        0xB4,
        "getfield",
        FieldAccess,
        FieldRef,
        DescriptorDriven,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    def(
        0xB5,
        "putfield",
        FieldAccess,
        FieldRef,
        DescriptorDriven,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    def(
        0xB6,
        "invokevirtual",
        MethodInvocation,
        MethodRef,
        DescriptorDriven,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    def(
        0xB7,
        "invokespecial",
        MethodInvocation,
        MethodRef,
        DescriptorDriven,
        NoLocal,
        FallThrough,
        InstructionSpecific,
    ),
    def(
        0xB8,
        "invokestatic",
        MethodInvocation,
        MethodRef,
        DescriptorDriven,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    def(
        0xB9,
        "invokeinterface",
        MethodInvocation,
        InterfaceMethodRef,
        DescriptorDriven,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    InstructionSemanticDefinition {
        opcode: 0xBA,
        mnemonic: "invokedynamic",
        category: MethodInvocation,
        operand: DynamicCallSite,
        stack_rule: DescriptorDriven,
        local_access: NoLocal,
        control: FallThrough,
        exception: InstructionSpecific,
        version: VersionContract {
            minimum_major: 51,
            maximum_major: None,
        },
        legacy_unsupported: false,
    },
    def(
        0xBB,
        "new",
        ObjectCreation,
        ClassType,
        TypeDependent,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    def(
        0xBC,
        "newarray",
        ObjectCreation,
        PrimitiveArrayType,
        TypeDependent,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    def(
        0xBD,
        "anewarray",
        ObjectCreation,
        ClassType,
        TypeDependent,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    def(
        0xBE,
        "arraylength",
        ArrayAccess,
        NoOperand,
        Fixed,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    def(
        0xBF,
        "athrow",
        Exception,
        NoOperand,
        Fixed,
        NoLocal,
        Throw,
        UnconditionalExceptionalTransfer,
    ),
    def(
        0xC0,
        "checkcast",
        TypeChecking,
        ClassType,
        TypeDependent,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    def(
        0xC1,
        "instanceof",
        TypeChecking,
        ClassType,
        TypeDependent,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    ),
    def(
        0xC2,
        "monitorenter",
        Monitor,
        NoOperand,
        Fixed,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    def(
        0xC3,
        "monitorexit",
        Monitor,
        NoOperand,
        Fixed,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    def(
        0xC4,
        "wide",
        Extended,
        WideModified,
        Custom,
        NoLocal,
        FallThrough,
        NoExceptionalTransfer,
    ),
    def(
        0xC5,
        "multianewarray",
        ObjectCreation,
        MultiArrayType,
        TypeDependent,
        NoLocal,
        FallThrough,
        MayTransferToHandler,
    ),
    cond_branch(0xC6, "ifnull"),
    cond_branch(0xC7, "ifnonnull"),
    def(
        0xC8,
        "goto_w",
        UnconditionalBranchCategory,
        BranchOffset,
        Fixed,
        NoLocal,
        UnconditionalBranch,
        NoExceptionalTransfer,
    ),
    InstructionSemanticDefinition {
        opcode: 0xC9,
        mnemonic: "jsr_w",
        category: SubroutineCategory,
        operand: BranchOffset,
        stack_rule: Custom,
        local_access: NoLocal,
        control: Subroutine,
        exception: NoExceptionalTransfer,
        version: VersionContract {
            minimum_major: 45,
            maximum_major: Some(50),
        },
        legacy_unsupported: true,
    },
];

/// Opcode -> definition index lookup (256 entries).
static LOOKUP: [Option<u16>; 256] = build_lookup();

const fn build_lookup() -> [Option<u16>; 256] {
    let mut table = [None; 256];
    let mut index = 0;
    while index < DEFINITIONS.len() {
        table[DEFINITIONS[index].opcode as usize] = Some(index as u16);
        index += 1;
    }
    table
}

/// Queries the semantic definition of an opcode; reserved/undefined
/// encodings return `None`.
pub fn semantic_definition(opcode: u8) -> Option<&'static InstructionSemanticDefinition> {
    LOOKUP[opcode as usize].map(|index| &DEFINITIONS[index as usize])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::bytecode::opcode;

    #[test]
    fn every_standard_opcode_has_a_definition() {
        // Cross-check against the M1 registry: no gaps, no duplicates.
        for entry in opcode::DEFINITIONS {
            if entry.encoding == crate::classfile::bytecode::opcode::InstructionEncoding::Reserved {
                assert!(semantic_definition(entry.opcode).is_none());
                continue;
            }
            let definition = semantic_definition(entry.opcode)
                .unwrap_or_else(|| panic!("missing semantic definition for {}", entry.mnemonic));
            assert_eq!(definition.mnemonic, entry.mnemonic);
            assert_eq!(definition.opcode, entry.opcode);
        }
        assert_eq!(DEFINITIONS.len(), 202);
    }

    #[test]
    fn categories_follow_the_classification() {
        assert_eq!(semantic_definition(0x03).unwrap().category, ConstantLoading);
        assert_eq!(
            semantic_definition(0x15).unwrap().category,
            LocalVariableAccess
        );
        assert_eq!(semantic_definition(0x2E).unwrap().category, ArrayAccess);
        assert_eq!(
            semantic_definition(0x59).unwrap().category,
            StackManipulation
        );
        assert_eq!(semantic_definition(0x60).unwrap().category, Arithmetic);
        assert_eq!(
            semantic_definition(0x85).unwrap().category,
            NumericConversion
        );
        assert_eq!(semantic_definition(0x94).unwrap().category, Comparison);
        assert_eq!(
            semantic_definition(0x99).unwrap().category,
            ConditionalBranchCategory
        );
        assert_eq!(
            semantic_definition(0xA7).unwrap().category,
            UnconditionalBranchCategory
        );
        assert_eq!(
            semantic_definition(0xA8).unwrap().category,
            SubroutineCategory
        );
        assert_eq!(
            semantic_definition(0xB6).unwrap().category,
            MethodInvocation
        );
        assert_eq!(semantic_definition(0xBB).unwrap().category, ObjectCreation);
        assert_eq!(semantic_definition(0xB2).unwrap().category, FieldAccess);
        assert_eq!(semantic_definition(0xC0).unwrap().category, TypeChecking);
        assert_eq!(semantic_definition(0xC2).unwrap().category, Monitor);
        assert_eq!(semantic_definition(0xAC).unwrap().category, ReturnCategory);
        assert_eq!(semantic_definition(0xBF).unwrap().category, Exception);
        assert_eq!(semantic_definition(0xC4).unwrap().category, Extended);
    }

    #[test]
    fn version_contracts_follow_jvms() {
        assert_eq!(semantic_definition(0xBA).unwrap().version.minimum_major, 51);
        for opcode in [0xA8, 0xA9, 0xC9] {
            let definition = semantic_definition(opcode).unwrap();
            assert_eq!(definition.version.maximum_major, Some(50));
            assert!(definition.legacy_unsupported);
        }
        assert!(!semantic_definition(0xB6).unwrap().legacy_unsupported);
    }

    #[test]
    fn control_contracts_are_correct() {
        assert_eq!(semantic_definition(0x00).unwrap().control, FallThrough);
        assert_eq!(
            semantic_definition(0x99).unwrap().control,
            ConditionalBranch
        );
        assert_eq!(
            semantic_definition(0xA7).unwrap().control,
            UnconditionalBranch
        );
        assert_eq!(semantic_definition(0xAA).unwrap().control, Switch);
        assert_eq!(semantic_definition(0xAB).unwrap().control, Switch);
        assert_eq!(semantic_definition(0xB1).unwrap().control, Return);
        assert_eq!(semantic_definition(0xBF).unwrap().control, Throw);
        assert_eq!(semantic_definition(0xA8).unwrap().control, Subroutine);
    }

    #[test]
    fn exception_contracts_distinguish_throwing_instructions() {
        assert_eq!(
            semantic_definition(0x6C).unwrap().exception,
            MayTransferToHandler
        ); // idiv
        assert_eq!(
            semantic_definition(0x6E).unwrap().exception,
            NoExceptionalTransfer
        ); // fdiv
        assert_eq!(
            semantic_definition(0x70).unwrap().exception,
            MayTransferToHandler
        ); // irem
        assert_eq!(
            semantic_definition(0xBF).unwrap().exception,
            UnconditionalExceptionalTransfer
        );
        assert_eq!(
            semantic_definition(0xB7).unwrap().exception,
            InstructionSpecific
        );
        assert_eq!(
            semantic_definition(0x03).unwrap().exception,
            NoExceptionalTransfer
        );
        assert_eq!(
            semantic_definition(0x2E).unwrap().exception,
            MayTransferToHandler
        );
    }

    #[test]
    fn local_access_kinds() {
        assert_eq!(semantic_definition(0x15).unwrap().local_access, Read);
        assert_eq!(semantic_definition(0x36).unwrap().local_access, Write);
        assert_eq!(semantic_definition(0x84).unwrap().local_access, ReadWrite);
        assert_eq!(semantic_definition(0x60).unwrap().local_access, NoLocal);
    }

    #[test]
    fn stack_rules_match_resolution_needs() {
        assert_eq!(
            semantic_definition(0xB6).unwrap().stack_rule,
            DescriptorDriven
        );
        assert_eq!(
            semantic_definition(0xB2).unwrap().stack_rule,
            DescriptorDriven
        );
        assert_eq!(
            semantic_definition(0xBA).unwrap().stack_rule,
            DescriptorDriven
        );
        assert_eq!(semantic_definition(0x59).unwrap().stack_rule, Permutation);
        assert_eq!(semantic_definition(0x12).unwrap().stack_rule, TypeDependent);
        assert_eq!(semantic_definition(0x32).unwrap().stack_rule, TypeDependent);
        assert_eq!(semantic_definition(0x60).unwrap().stack_rule, Fixed);
        assert_eq!(semantic_definition(0xC4).unwrap().stack_rule, Custom);
    }

    #[test]
    fn operand_kinds_match_encodings() {
        assert_eq!(
            semantic_definition(0xB9).unwrap().operand,
            InterfaceMethodRef
        );
        assert_eq!(semantic_definition(0xBA).unwrap().operand, DynamicCallSite);
        assert_eq!(
            semantic_definition(0xBC).unwrap().operand,
            PrimitiveArrayType
        );
        assert_eq!(semantic_definition(0xC5).unwrap().operand, MultiArrayType);
        assert_eq!(semantic_definition(0xAA).unwrap().operand, SwitchTable);
        assert_eq!(semantic_definition(0x10).unwrap().operand, Immediate);
    }
}
