//! playact2 procedural macro: `#[derive(BTNode)]` node port declarations, manifest, and `Default` generation.

use proc_macro::TokenStream;
use quote::quote;
use syn::ext::IdentExt;
use syn::{
    Attribute, Data, DeriveInput, Fields, GenericArgument, Ident, LitBool, LitStr, PathArguments,
    Type, parse_macro_input,
};

fn port_name_error(name: &str) -> Option<String> {
    if matches!(name, "ID" | "name") {
        return Some(format!(
            "port field '{name}' is a reserved port attribute name"
        ));
    }
    if !name.chars().next().is_some_and(char::is_alphabetic) {
        return Some(format!("port field '{name}' must begin with a letter"));
    }
    None
}

/// Derives `NodeManifest` and `Default` for a node struct.
///
/// Container attribute: `#[node(name = "...", kind = "action|condition|control|decorator", description = "...")]`
/// Port field: `#[port(input|output|inout, required = false, default = "...", description = "...", convertible)]`
#[proc_macro_derive(BTNode, attributes(node, port))]
pub fn derive_bt_node(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match expand(input) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

struct NodeAttrs {
    name: Option<LitStr>,
    kind: Option<LitStr>,
    description: Option<LitStr>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Input,
    Output,
    InOut,
}

impl Direction {
    fn ident(self) -> Ident {
        let name = match self {
            Direction::Input => "Input",
            Direction::Output => "Output",
            Direction::InOut => "InOut",
        };
        Ident::new(name, proc_macro2::Span::call_site())
    }
}

struct PortMeta {
    direction: Direction,
    required: bool,
    default: Option<LitStr>,
    description: Option<LitStr>,
    convertible: bool,
}

fn parse_node_attrs(attrs: &[Attribute]) -> syn::Result<NodeAttrs> {
    let mut out = NodeAttrs {
        name: None,
        kind: None,
        description: None,
    };
    for attr in attrs {
        if !attr.path().is_ident("node") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("name") {
                out.name = Some(meta.value()?.parse()?);
                Ok(())
            } else if meta.path.is_ident("kind") {
                out.kind = Some(meta.value()?.parse()?);
                Ok(())
            } else if meta.path.is_ident("description") {
                out.description = Some(meta.value()?.parse()?);
                Ok(())
            } else {
                Err(meta.error("unknown #[node] attribute option"))
            }
        })?;
    }
    Ok(out)
}

fn parse_port_attrs(attrs: &[Attribute]) -> syn::Result<Option<PortMeta>> {
    if !attrs.iter().any(|attr| attr.path().is_ident("port")) {
        return Ok(None);
    }
    let mut direction: Option<Direction> = None;
    let mut required = true;
    let mut default: Option<LitStr> = None;
    let mut description: Option<LitStr> = None;
    let mut convertible = false;

    for attr in attrs {
        if !attr.path().is_ident("port") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("input") {
                if direction.replace(Direction::Input).is_some() {
                    return Err(meta.error("duplicate port direction"));
                }
                Ok(())
            } else if meta.path.is_ident("output") {
                if direction.replace(Direction::Output).is_some() {
                    return Err(meta.error("duplicate port direction"));
                }
                Ok(())
            } else if meta.path.is_ident("inout") {
                if direction.replace(Direction::InOut).is_some() {
                    return Err(meta.error("duplicate port direction"));
                }
                Ok(())
            } else if meta.path.is_ident("required") {
                let value: LitBool = meta.value()?.parse()?;
                required = value.value;
                Ok(())
            } else if meta.path.is_ident("default") {
                default = Some(meta.value()?.parse()?);
                Ok(())
            } else if meta.path.is_ident("description") {
                description = Some(meta.value()?.parse()?);
                Ok(())
            } else if meta.path.is_ident("convertible") {
                convertible = true;
                Ok(())
            } else {
                Err(meta.error("unknown #[port] attribute option"))
            }
        })?;
    }

    let direction = direction.ok_or_else(|| {
        syn::Error::new(
            proc_macro2::Span::call_site(),
            "missing port direction (input/output/inout)",
        )
    })?;
    Ok(Some(PortMeta {
        direction,
        required,
        default,
        description,
        convertible,
    }))
}

fn extract_inner_type(ty: &Type, direction: Direction) -> syn::Result<Type> {
    let expected = direction.ident().to_string();
    let err = || syn::Error::new_spanned(ty, format!("port field must have type {expected}<T>"));
    let Type::Path(type_path) = ty else {
        return Err(err());
    };
    let Some(segment) = type_path.path.segments.last() else {
        return Err(err());
    };
    if segment.ident != expected {
        return Err(err());
    }
    let PathArguments::AngleBracketed(args) = &segment.arguments else {
        return Err(err());
    };
    if args.args.len() != 1 {
        return Err(err());
    }
    match args.args.first() {
        Some(GenericArgument::Type(inner)) => Ok(inner.clone()),
        _ => Err(err()),
    }
}

fn default_pointer_key(text: &str, port_name: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed == "=" || trimmed == "{=}" {
        return Some(port_name.to_string());
    }
    if trimmed.len() >= 3 && trimmed.starts_with('{') && trimmed.ends_with('}') {
        let inner = &trimmed[1..trimmed.len() - 1];
        // Mirror `resolve_port_pointer`: `{@key}` targets the canonical shared-blackboard key `key`.
        let key = match inner.strip_prefix('@') {
            Some(rest) if !rest.is_empty() => rest,
            _ => inner,
        };
        return Some(key.to_string());
    }
    None
}

fn validate_builtin_default(ty: &Type, lit: &LitStr) -> syn::Result<()> {
    let Type::Path(type_path) = ty else {
        return Ok(());
    };
    let Some(segment) = type_path.path.segments.last() else {
        return Ok(());
    };
    if !segment.arguments.is_empty() {
        return Ok(());
    }
    let original = lit.value();
    // `parse_port_text` routes `json:` payloads to `PortValue::from_port_json`; accept that prefix here too.
    let text = original.strip_prefix("json:").unwrap_or(original.as_str());
    let invalid = |expected: &str| {
        syn::Error::new_spanned(
            lit,
            format!("invalid default value '{original}' for port type {expected}"),
        )
    };
    match segment.ident.to_string().as_str() {
        "bool" => {
            if !matches!(
                text,
                "1" | "true" | "TRUE" | "True" | "0" | "false" | "FALSE" | "False"
            ) {
                return Err(invalid("bool"));
            }
        }
        "i8" => {
            text.parse::<i8>().map_err(|_| invalid("i8"))?;
        }
        "i16" => {
            text.parse::<i16>().map_err(|_| invalid("i16"))?;
        }
        "i32" => {
            text.parse::<i32>().map_err(|_| invalid("i32"))?;
        }
        "i64" => {
            text.parse::<i64>().map_err(|_| invalid("i64"))?;
        }
        "i128" => {
            text.parse::<i128>().map_err(|_| invalid("i128"))?;
        }
        "isize" => {
            text.parse::<isize>().map_err(|_| invalid("isize"))?;
        }
        "u8" => {
            text.parse::<u8>().map_err(|_| invalid("u8"))?;
        }
        "u16" => {
            text.parse::<u16>().map_err(|_| invalid("u16"))?;
        }
        "u32" => {
            text.parse::<u32>().map_err(|_| invalid("u32"))?;
        }
        "u64" => {
            text.parse::<u64>().map_err(|_| invalid("u64"))?;
        }
        "u128" => {
            text.parse::<u128>().map_err(|_| invalid("u128"))?;
        }
        "usize" => {
            text.parse::<usize>().map_err(|_| invalid("usize"))?;
        }
        "f32" => {
            text.parse::<f32>().map_err(|_| invalid("f32"))?;
        }
        "f64" => {
            text.parse::<f64>().map_err(|_| invalid("f64"))?;
        }
        "String" => {}
        _ => {}
    }
    Ok(())
}

fn is_builtin_convertible(ty: &Type) -> bool {
    let Type::Path(type_path) = ty else {
        return false;
    };
    let Some(segment) = type_path.path.segments.last() else {
        return false;
    };
    if !segment.arguments.is_empty() {
        return false;
    }
    matches!(
        segment.ident.to_string().as_str(),
        "bool"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "f32"
            | "f64"
            | "String"
    )
}

fn expand(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let generics = input.generics.clone();
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let ident = input.ident;
    let node_attrs = parse_node_attrs(&input.attrs)?;

    let name_lit = node_attrs
        .name
        .unwrap_or_else(|| LitStr::new(&ident.to_string(), proc_macro2::Span::call_site()));
    let kind_variant = match node_attrs.kind.as_ref().map(|lit| lit.value()) {
        None => Ident::new("Action", proc_macro2::Span::call_site()),
        Some(kind) => match kind.as_str() {
            "action" => Ident::new("Action", proc_macro2::Span::call_site()),
            "condition" => Ident::new("Condition", proc_macro2::Span::call_site()),
            "control" => Ident::new("Control", proc_macro2::Span::call_site()),
            "decorator" => Ident::new("Decorator", proc_macro2::Span::call_site()),
            other => {
                return Err(syn::Error::new(
                    proc_macro2::Span::call_site(),
                    format!(
                        "unknown node kind '{other}', expected action|condition|control|decorator"
                    ),
                ));
            }
        },
    };

    let Data::Struct(data_struct) = input.data else {
        return Err(syn::Error::new_spanned(
            ident,
            "BTNode can only be derived for structs",
        ));
    };

    let mut manifest_ports = Vec::new();
    let mut field_inits = Vec::new();
    let mut port_applies: Vec<proc_macro2::TokenStream> = Vec::new();

    match &data_struct.fields {
        Fields::Named(fields) => {
            for field in &fields.named {
                let field_ident = field.ident.clone().expect("named field");
                let Some(meta) = parse_port_attrs(&field.attrs)? else {
                    field_inits.push(quote!(#field_ident: ::core::default::Default::default()));
                    continue;
                };
                if meta.default.is_some() && meta.direction == Direction::Output {
                    return Err(syn::Error::new_spanned(
                        &field.ty,
                        "output ports cannot have a default value",
                    ));
                }
                let inner_ty = extract_inner_type(&field.ty, meta.direction)?;
                let port_ident = field_ident.unraw();
                let port_name_str = port_ident.to_string();
                if let Some(message) = port_name_error(&port_name_str) {
                    return Err(syn::Error::new(field_ident.span(), message));
                }
                let port_name = LitStr::new(&port_name_str, field_ident.span());
                let default_key = meta
                    .default
                    .as_ref()
                    .and_then(|default| default_pointer_key(&default.value(), &port_name_str));
                let dir_ident = meta.direction.ident();
                let required = meta.required;
                let auto_convertible = meta.convertible
                    || (meta.default.is_some() && default_key.is_none())
                    || is_builtin_convertible(&inner_ty);
                let ctor = if auto_convertible {
                    quote!(::playact2::PortManifest::convertible::<#inner_ty>(
                        #port_name,
                        ::playact2::PortDirection::#dir_ident
                    ))
                } else {
                    quote!(::playact2::PortManifest::new::<#inner_ty>(
                        #port_name,
                        ::playact2::PortDirection::#dir_ident
                    ))
                };
                let mut manifest_extra = quote!();
                if let Some(default) = &meta.default {
                    manifest_extra = quote!(#manifest_extra.default_value(#default));
                }
                if let Some(description) = &meta.description {
                    manifest_extra = quote!(#manifest_extra.description(#description));
                }
                let manifest_expr = quote!(#ctor.required(#required)#manifest_extra);
                manifest_ports.push(manifest_expr);

                let key = match &default_key {
                    Some(key_name) => {
                        let key_lit = LitStr::new(key_name, field_ident.span());
                        quote!(::playact2::Key::new(#key_lit))
                    }
                    None => quote!(::playact2::Key::new(#port_name)),
                };
                let base = match meta.direction {
                    Direction::Input => {
                        quote!(::playact2::Input::new(#key).with_logical_name(#port_name))
                    }
                    Direction::Output => {
                        quote!(::playact2::Output::new(#key).with_logical_name(#port_name))
                    }
                    Direction::InOut => {
                        quote!(::playact2::InOut::new(#key).with_logical_name(#port_name))
                    }
                };
                let mut init_extra = quote!();
                if !required {
                    init_extra = quote!(#init_extra.optional());
                }
                let parser_extra = if auto_convertible
                    && matches!(meta.direction, Direction::Input | Direction::InOut)
                {
                    quote!(.with_parser(::playact2::parse_port_text::<#inner_ty>))
                } else {
                    quote!()
                };
                let init = if let Some(default) = &meta.default {
                    if default_key.is_some() {
                        quote!(#base #init_extra #parser_extra)
                    } else {
                        validate_builtin_default(&inner_ty, default)?;
                        quote!(#base #init_extra #parser_extra.with_default_result(
                            ::playact2::parse_port_text::<#inner_ty>(#default)
                        ))
                    }
                } else {
                    quote!(#base #init_extra #parser_extra)
                };
                field_inits.push(quote!(#field_ident: #init));

                let apply = match meta.direction {
                    Direction::Output => quote! {
                        if let Some(raw) = ::playact2::port_value(ports, #port_name) {
                            if let Some(key_name) = ::playact2::resolve_port_pointer(raw, #port_name) {
                                node.#field_ident.set_key(::playact2::Key::new(key_name.to_string()));
                            } else {
                                return ::core::result::Result::Err(::playact2::Error::Port(
                                    ::playact2::PortError::LiteralNotAllowed {
                                        port: #port_name.to_string(),
                                    },
                                ));
                            }
                        }
                    },
                    Direction::Input | Direction::InOut => {
                        let reset_pointer_key = if default_key.is_some() {
                            quote! {
                                node.#field_ident.set_key(::playact2::Key::new(#port_name));
                            }
                        } else {
                            quote!()
                        };
                        quote! {
                            if let Some(raw) = ::playact2::port_value(ports, #port_name) {
                                if let Some(key_name) = ::playact2::resolve_port_pointer(raw, #port_name) {
                                    node.#field_ident.set_key(::playact2::Key::new(key_name.to_string()));
                                } else {
                                    let parsed: #inner_ty = ::playact2::parse_port_literal::<#inner_ty>(
                                        manifest
                                            .port(#port_name)
                                            .expect("manifest must declare port"),
                                        raw,
                                    )?;
                                    #reset_pointer_key
                                    node.#field_ident.set_default(parsed);
                                }
                            }
                        }
                    }
                };
                port_applies.push(apply);
            }
        }
        Fields::Unit => {}
        Fields::Unnamed(_) => {
            return Err(syn::Error::new_spanned(
                ident,
                "BTNode requires named fields or a unit struct",
            ));
        }
    }

    let default_body = match &data_struct.fields {
        Fields::Unit => quote!(Self),
        Fields::Named(_) => quote!(Self { #(#field_inits),* }),
        Fields::Unnamed(_) => unreachable!(),
    };

    let manifest_expr = match &node_attrs.description {
        Some(description) => quote!(
            ::playact2::NodeManifestInfo::new(
                #name_lit,
                ::playact2::NodeKind::#kind_variant,
                &[#(#manifest_ports),*]
            )
            .description(#description)
        ),
        None => quote!(
            ::playact2::NodeManifestInfo::new(
                #name_lit,
                ::playact2::NodeKind::#kind_variant,
                &[#(#manifest_ports),*]
            )
        ),
    };

    let node_init = if port_applies.is_empty() {
        quote!(let node = <Self as ::core::default::Default>::default();)
    } else {
        quote!(let mut node = <Self as ::core::default::Default>::default();)
    };

    Ok(quote! {
        impl #impl_generics ::playact2::NodeManifest for #ident #ty_generics #where_clause {
            const MANIFEST: ::playact2::NodeManifestInfo = #manifest_expr;
        }

        impl #impl_generics ::core::default::Default for #ident #ty_generics #where_clause {
            fn default() -> Self {
                #default_body
            }
        }

        impl #impl_generics ::playact2::FromPortValues for #ident #ty_generics #where_clause {
            fn from_port_values(
                ports: &[::playact2::PortValueDef],
            ) -> ::core::result::Result<Self, ::playact2::Error> {
                let manifest = <Self as ::playact2::NodeManifest>::MANIFEST;
                ::playact2::validate_ports(manifest, ports)?;
                #node_init
                #(#port_applies)*
                ::core::result::Result::Ok(node)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{default_pointer_key, port_name_error};

    #[test]
    fn port_name_error_matches_runtime_rules_for_field_names() {
        for valid in ["target", "speed", "value_1", "Speed", "检查"] {
            assert_eq!(port_name_error(valid), None, "{valid}");
        }
        for invalid in ["_private", "name", "ID"] {
            assert!(port_name_error(invalid).is_some(), "{invalid}");
        }
    }

    #[test]
    fn default_pointer_key_matches_port_pointer_syntax() {
        assert_eq!(
            default_pointer_key("{point}", "pointB").as_deref(),
            Some("point")
        );
        assert_eq!(
            default_pointer_key(" {=} ", "pointD").as_deref(),
            Some("pointD")
        );
        assert_eq!(
            default_pointer_key("{@global}", "point").as_deref(),
            Some("global")
        );
        assert_eq!(default_pointer_key("=", "x").as_deref(), Some("x"));
        assert_eq!(default_pointer_key("5", "x"), None);
        assert_eq!(default_pointer_key("{}", "x"), None);
    }
}
