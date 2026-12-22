//! Reads and writes .NET assemblies (ECMA-335) and reads portable PDBs.
//!
//! * [`Assembly`] reads a DLL: types, members, signatures, IL, attributes, resources, P/Invoke.
//! * [`Pdb`] tells which line of source an instruction came from.
//! * [`AssemblyBuilder`] writes a DLL.
//!
//! The reader is made for DLLs from strangers. It never panics, never reads outside the file and
//! never allocates or recurses without a limit. It is also strict: a file that breaks a rule is
//! refused with the reason, because the runtime might see something else in it than we do.
//!
//! IL is only the whole story if [`Assembly::native_code`] is `None`. What it may do is decided in
//! `patchbay-check`.

// Everything that sees untrusted bytes.
#[deny(clippy::indexing_slicing)]
mod assembly;
#[deny(clippy::indexing_slicing)]
mod bytes;
#[deny(clippy::indexing_slicing)]
mod constant;
#[deny(clippy::indexing_slicing)]
mod il;
#[deny(clippy::indexing_slicing)]
mod metadata;
#[deny(clippy::indexing_slicing)]
mod names;
#[deny(clippy::indexing_slicing)]
mod pdb;
#[deny(clippy::indexing_slicing)]
mod pe;
#[deny(clippy::indexing_slicing)]
mod signature;

mod code;
mod error;
mod opcode;
mod schema;
mod writer;

pub use assembly::{
    Assembly, AssemblyRef, Attribute, Event, Field, GenericParam, Member, Method, PInvoke, Param,
    Property, Resource, TypeDef,
};
pub use code::Code;
pub use constant::{AttributeValues, Constant, NamedValue, Value};
pub use error::{Error, Result};
pub use il::{Body, Clause, ClauseKind, Instruction, Operand};
pub use names::{ReflectionName, Suffix, TypeName};
pub use opcode::{Opcode, OperandKind};
pub use pdb::{Location, Pdb, SequencePoint, Span};
pub use schema::{StringToken, Table, Token};
pub use signature::{CallingConvention, MemberSig, MethodSig, PropertySig, Type};
pub use writer::{AssemblyBuilder, MethodDefinition, ParamDefinition, TypeDefinition, WriteError};
