//! Turns everything the reader finds in an assembly into text. `dotnet/Program.cs` writes the same
//! text with `System.Reflection.Metadata`, so the two can be compared line by line.

use patchbay_clr::*;
use std::fmt::Write;

pub fn dump(assembly: &Assembly, pdb: Option<&Pdb>) -> String {
    let mut out = String::new();
    let line = &mut out;
    for table in Table::ALL.iter().filter(|table| !table.is_debug()) {
        writeln!(line, "rows {table:?} {}", assembly.row_count(*table)).unwrap();
    }
    writeln!(
        line,
        "assembly {} {:?} '{}' {}",
        assembly.name(),
        assembly.version(),
        assembly.culture(),
        hex(assembly.public_key())
    )
    .unwrap();
    writeln!(
        line,
        "mvid {}",
        hex(&assembly.module_version_id().unwrap_or_default())
    )
    .unwrap();
    for reference in assembly.references() {
        let AssemblyRef {
            name,
            version,
            culture,
            key,
            ..
        } = reference;
        writeln!(line, "ref {name} {version:?} '{culture}' {}", hex(key)).unwrap();
    }
    for library in assembly.native_libraries() {
        writeln!(line, "library {library}").unwrap();
    }
    for resource in assembly.resources() {
        let data = resource
            .data()
            .map(|data| data.map_or("elsewhere".into(), hash));
        writeln!(line, "resource {} {}", resource.name(), text(data)).unwrap();
    }
    attributes(line, assembly, Token::ASSEMBLY);
    attributes(line, assembly, Token::MODULE);
    for ty in assembly.types() {
        let base = ty
            .base()
            .map_or("none".into(), |base| text(type_text(assembly, base)));
        let layout = match ty.layout().unwrap_or_default() {
            (_, size) if size > i32::MAX as u32 => "too large".into(),
            layout => format!("{layout:?}"),
        };
        writeln!(
            line,
            "type {} {:x} : {base} {layout}",
            ty.full_name(),
            ty.flags()
        )
        .unwrap();
        attributes(line, assembly, ty.token());
        generics(line, assembly, ty.token());
        for interface in ty.interfaces() {
            writeln!(line, " implements {}", text(type_text(assembly, interface))).unwrap();
        }
        for (body, declaration) in ty.overrides() {
            writeln!(
                line,
                " override {} {}",
                member_text(assembly, body),
                member_text(assembly, declaration)
            )
            .unwrap();
        }
        for field in ty.fields() {
            assert_eq!(field.declaring_type().token(), ty.token());
            let signature = text(field.signature().map(|ty| show(&assembly.name_type(&ty))));
            let offset = field.offset().map_or(-1, i64::from);
            let value = text(field.constant().map(constant));
            writeln!(
                line,
                " field {} {:x} {signature} @{offset} = {value}",
                field.name(),
                field.flags()
            )
            .unwrap();
            attributes(line, assembly, field.token());
        }
        for method in ty.methods() {
            assert_eq!(method.declaring_type().token(), ty.token());
            method_text(line, assembly, method, pdb);
        }
        for property in ty.properties() {
            let signature = property.signature().map(|signature| {
                let params: Vec<_> = signature
                    .params
                    .iter()
                    .map(|ty| show(&assembly.name_type(ty)))
                    .collect();
                format!(
                    "{} {} ({})",
                    signature.has_this,
                    show(&assembly.name_type(&signature.ty)),
                    params.join(", ")
                )
            });
            writeln!(
                line,
                " property {} {:x} {} get {} set {}",
                property.name(),
                property.flags(),
                text(signature),
                name(property.getter()),
                name(property.setter())
            )
            .unwrap();
            attributes(line, assembly, property.token());
        }
        for event in ty.events() {
            let ty = event
                .ty()
                .map_or("none".into(), |ty| text(type_text(assembly, ty)));
            writeln!(
                line,
                " event {} {ty} add {} remove {}",
                event.name(),
                name(event.add()),
                name(event.remove())
            )
            .unwrap();
            attributes(line, assembly, event.token());
        }
    }
    for token in assembly
        .tokens(Table::TypeRef)
        .chain(assembly.tokens(Table::TypeSpec))
    {
        writeln!(line, "{token:?} {}", text(type_text(assembly, token))).unwrap();
    }
    for token in assembly
        .tokens(Table::MemberRef)
        .chain(assembly.tokens(Table::MethodSpec))
    {
        writeln!(line, "{token:?} {}", member_text(assembly, token)).unwrap();
    }
    out
}

fn name(method: Option<Method>) -> String {
    method.map_or("none".into(), |method| method.name().to_owned())
}

fn method_text(line: &mut String, assembly: &Assembly, method: Method, pdb: Option<&Pdb>) {
    let signature = text(
        method
            .signature()
            .map(|signature| method_sig(&assembly.name_method(&signature))),
    );
    writeln!(
        line,
        " method {} {:x} {:x} {signature}",
        method.name(),
        method.flags(),
        method.impl_flags()
    )
    .unwrap();
    attributes(line, assembly, method.token());
    generics(line, assembly, method.token());
    for param in method.params() {
        let default = text(param.default().map(constant));
        writeln!(
            line,
            "  param {} {} {:x} = {default}",
            param.sequence(),
            param.name(),
            param.flags()
        )
        .unwrap();
        attributes(line, assembly, param.token());
    }
    if let Some(PInvoke {
        library,
        entry_point,
        flags,
    }) = method.pinvoke()
    {
        writeln!(line, "  pinvoke {library} {entry_point} {flags:x}").unwrap();
    }
    match method.body() {
        Ok(None) => {}
        Ok(Some(body)) => body_text(line, assembly, &body),
        Err(_) => writeln!(line, "  error").unwrap(),
    }
    let Some(pdb) = pdb else { return };
    let Ok(points) = pdb.sequence_points(method.token()) else {
        return writeln!(line, "  lines: error").unwrap();
    };
    for SequencePoint {
        offset,
        document,
        span,
    } in points
    {
        let name = text(pdb.document_name(document));
        let span = span.map_or("hidden".into(), |span| {
            format!(
                "{}:{}-{}:{}",
                span.line, span.column, span.end_line, span.end_column
            )
        });
        writeln!(line, "  line {offset} {name} {span}").unwrap();
    }
}

fn body_text(line: &mut String, assembly: &Assembly, body: &Body) {
    let locals: Vec<_> = body
        .locals
        .iter()
        .map(|ty| show(&assembly.name_type(ty)))
        .collect();
    let mut code = String::new();
    for Instruction {
        offset,
        opcode,
        operand,
    } in &body.instructions
    {
        let operand = match operand {
            Operand::None => String::new(),
            Operand::I32(value) => value.to_string(),
            Operand::I64(value) => value.to_string(),
            Operand::F32(value) => format!("{:x}", value.to_bits()),
            Operand::F64(value) => format!("{:x}", value.to_bits()),
            Operand::Variable(value) => value.to_string(),
            Operand::Target(target) => target.to_string(),
            Operand::Switch(targets) => format!("{targets:?}"),
            Operand::Token(token) => format!("{:x}", token.0),
            Operand::String(token) => hash(assembly.user_string(*token).unwrap().as_bytes()),
        };
        writeln!(code, "{offset} {} {operand}", opcode.name()).unwrap();
    }
    writeln!(
        line,
        "  body {} {} ({}) {} instructions {}",
        body.max_stack,
        body.init_locals,
        locals.join(", "),
        body.instructions.len(),
        hash(code.as_bytes())
    )
    .unwrap();
    for clause in &body.clauses {
        let kind = match clause.kind {
            ClauseKind::Catch(token) => format!("catch {:x}", token.0),
            ClauseKind::Filter { start } => format!("filter {start}"),
            ClauseKind::Finally => "finally".into(),
            ClauseKind::Fault => "fault".into(),
        };
        let Clause {
            try_start,
            try_end,
            handler_start,
            handler_end,
            ..
        } = clause;
        writeln!(
            line,
            "  try {try_start}-{try_end} {handler_start}-{handler_end} {kind}"
        )
        .unwrap();
    }
}

fn generics(line: &mut String, assembly: &Assembly, owner: Token) {
    for param in assembly.generic_params(owner) {
        let constraints: Vec<_> = param
            .constraints
            .iter()
            .map(|token| text(type_text(assembly, *token)))
            .collect();
        writeln!(
            line,
            "  generic {} {} {:x} ({})",
            param.index,
            param.name,
            param.flags,
            constraints.join(", ")
        )
        .unwrap();
    }
}

fn attributes(line: &mut String, assembly: &Assembly, target: Token) {
    for attribute in assembly.attributes(target) {
        let keywords = |ty: &TypeName| {
            (&*ty.name == "System.Diagnostics.Tracing.EventKeywords").then_some(Type::I64)
        };
        let values =
            attribute
                .values_with(&keywords)
                .map(|AttributeValues { positional, named }| {
                    let positional = positional.iter().map(value);
                    let named = named.iter().map(|argument| {
                        let kind = if argument.is_field {
                            "field"
                        } else {
                            "property"
                        };
                        format!("{kind} {}={}", argument.name, value(&argument.value))
                    });
                    positional.chain(named).collect::<Vec<_>>().join(", ")
                });
        writeln!(
            line,
            "  [{}({})]",
            text(attribute.type_name().map(|ty| ty.to_string())),
            text(values)
        )
        .unwrap();
    }
}

fn value(value: &Value) -> String {
    match value {
        Value::Constant(value) => constant(Some(value.clone())),
        Value::Type(name) => format!("typeof {name}"),
        Value::Enum { value, .. } => format!("enum {}", constant(Some(value.clone()))),
        Value::Array(elements) => {
            format!(
                "[{}]",
                elements
                    .iter()
                    .map(self::value)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
        Value::Boxed(inner) => self::value(inner),
    }
}

fn constant(value: Option<Constant>) -> String {
    match value {
        None => "none".into(),
        Some(Constant::Bool(value)) => value.to_string(),
        Some(Constant::Char(value)) => format!("char {value}"),
        Some(Constant::I8(value)) => value.to_string(),
        Some(Constant::U8(value)) => value.to_string(),
        Some(Constant::I16(value)) => value.to_string(),
        Some(Constant::U16(value)) => value.to_string(),
        Some(Constant::I32(value)) => value.to_string(),
        Some(Constant::U32(value)) => value.to_string(),
        Some(Constant::I64(value)) => value.to_string(),
        Some(Constant::U64(value)) => value.to_string(),
        Some(Constant::F32(value)) => format!("f32 {:x}", value.to_bits()),
        Some(Constant::F64(value)) => format!("f64 {:x}", value.to_bits()),
        Some(Constant::String(value)) => format!("text {}", hash(value.as_bytes())),
        Some(Constant::Null) => "null".into(),
    }
}

/// Type tokens are shown without saying whether they are structs, which references do not tell.
fn type_text(assembly: &Assembly, token: Token) -> Result<String> {
    match assembly.type_name(token) {
        Some(name) => Ok(format!("[{}]{name}", name.assembly)),
        None => assembly.resolve_type(token).map(|ty| show(&ty)),
    }
}

fn member_text(assembly: &Assembly, token: Token) -> String {
    text(assembly.resolve_member(token).map(|member| {
        let declaring = match &member.declaring {
            Type::Class(name) | Type::Value(name) => format!("[{}]{name}", name.assembly),
            other => show(other),
        };
        let signature = match &member.signature {
            MemberSig::Field(ty) => show(ty),
            MemberSig::Method(signature) => method_sig(signature),
        };
        let arguments: Vec<_> = member.generic_arguments.iter().map(show).collect();
        format!(
            "{declaring}::{} {signature} <{}>",
            member.name,
            arguments.join(", ")
        )
    }))
}

pub fn show(ty: &Type<TypeName>) -> String {
    let named = |kind: &str, name: &TypeName| format!("{kind} [{}]{name}", name.assembly);
    match ty {
        Type::Class(name) => named("class", name),
        Type::Value(name) => named("value", name),
        Type::Generic {
            value_type,
            name,
            arguments,
        } => {
            let arguments: Vec<_> = arguments.iter().map(show).collect();
            format!(
                "{}<{}>",
                named(if *value_type { "value" } else { "class" }, name),
                arguments.join(", ")
            )
        }
        Type::Array(element) => format!("{}[]", show(element)),
        Type::MultiArray {
            element,
            rank,
            sizes,
            lower_bounds,
        } => {
            format!("{}[{rank}; {sizes:?}; {lower_bounds:?}]", show(element))
        }
        Type::Pointer(target) => format!("{}*", show(target)),
        Type::ByRef(target) => format!("{}&", show(target)),
        Type::Pinned(target) => format!("{} pinned", show(target)),
        Type::TypeParam(index) => format!("!{index}"),
        Type::MethodParam(index) => format!("!!{index}"),
        Type::FunctionPointer(signature) => format!("method {}", method_sig(signature)),
        Type::Modified {
            required,
            modifier,
            ty,
        } => {
            let kind = if *required { "modreq" } else { "modopt" };
            format!("{} {kind}([{}]{modifier})", show(ty), modifier.assembly)
        }
        primitive => format!("{primitive:?}"),
    }
}

fn method_sig(signature: &MethodSig<TypeName>) -> String {
    let params: Vec<_> = signature.params.iter().map(show).collect();
    format!(
        "{:?} {} {} {} {} ({}) {}",
        signature.convention,
        signature.has_this,
        signature.explicit_this,
        signature.generic_count,
        show(&signature.ret),
        params.join(", "),
        signature.fixed_params.unwrap_or(signature.params.len())
    )
}

fn text(value: Result<String>) -> String {
    value.unwrap_or_else(|_| "error".into())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Length and FNV-1a, to keep the text short.
fn hash(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    });
    format!("{}:{hash:x}", bytes.len())
}
