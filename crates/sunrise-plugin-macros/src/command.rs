use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{FnArg, Ident, ItemFn, LitStr, Pat, Result, ReturnType, Token, Type};

use crate::util::{camel_case, extract_arc_state, parse_string_list};

#[derive(Clone)]
enum ArgKind {
    Bool,
    Int { min: i32, max: i32 },
    Float { min: f32, max: f32 },
    Double { min: f64, max: f64 },
    Word,
    QuotedString,
    GreedyString,
    EntitySelector,
    BlockPosition,
    Angle,
    GameMode,
    NamespacedKey,
    TimeTicks,
    Color,
}

struct ArgDecl {
    field: Ident,
    name: String,
    optional: bool,
    kind: ArgKind,
}

struct CommandConfig {
    name: LitStr,
    permission: Option<LitStr>,
    description: Option<LitStr>,
    usage: Option<LitStr>,
    aliases: Vec<LitStr>,
    args: Vec<ArgDecl>,
}

fn parse_command_config(input: ParseStream<'_>) -> Result<CommandConfig> {
    let mut name = if input.peek(LitStr) {
        let lit = input.parse::<LitStr>()?;
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
        Some(lit)
    } else {
        None
    };
    let mut permission = None;
    let mut description = None;
    let mut usage = None;
    let mut aliases = Vec::new();
    let mut args = Vec::new();

    while !input.is_empty() {
        let key = input.parse::<Ident>()?;
        input.parse::<Token![=]>()?;
        match key.to_string().as_str() {
            "name" => {
                if name.is_some() {
                    return Err(syn::Error::new(
                        key.span(),
                        "command name was specified twice",
                    ));
                }
                name = Some(input.parse()?);
            }
            "permission" => permission = Some(input.parse()?),
            "description" => description = Some(input.parse()?),
            "usage" => usage = Some(input.parse()?),
            "aliases" => aliases = parse_string_list(input)?,
            "args" => {
                let specs = parse_string_list(input)?;
                for spec in specs {
                    args.push(parse_arg_decl(&spec)?);
                }
            }
            other => {
                return Err(syn::Error::new(
                    key.span(),
                    format!("unknown `#[command]` option `{other}`"),
                ));
            }
        }
        if input.is_empty() {
            break;
        }
        input.parse::<Token![,]>()?;
    }

    let Some(name) = name else {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            "`#[command]` requires a command name as its first argument",
        ));
    };
    if name.value().trim().is_empty() {
        return Err(syn::Error::new(
            name.span(),
            "command name must not be empty",
        ));
    }
    Ok(CommandConfig {
        name,
        permission,
        description,
        usage,
        aliases,
        args,
    })
}

fn parse_arg_decl(lit: &LitStr) -> Result<ArgDecl> {
    let raw = lit.value();
    let Some((lhs, rhs)) = raw.split_once(':') else {
        return Err(syn::Error::new(
            lit.span(),
            "argument spec must be `name:type`, e.g. `amount:int(1..64)`",
        ));
    };
    let lhs = lhs.trim();
    let (name, optional) = if let Some(stripped) = lhs.strip_suffix('?') {
        (stripped.trim(), true)
    } else {
        (lhs, false)
    };
    if name.is_empty() {
        return Err(syn::Error::new(
            lit.span(),
            "argument name must not be empty",
        ));
    }
    let field = syn::parse_str::<Ident>(name).map_err(|_| {
        syn::Error::new(
            lit.span(),
            format!("argument name `{name}` is not a valid Rust identifier"),
        )
    })?;
    let rhs = rhs.trim();
    let (base, range) = match rhs.find('(') {
        Some(index) => {
            if !rhs.ends_with(')') {
                return Err(syn::Error::new(
                    lit.span(),
                    "argument range must close with `)`",
                ));
            }
            (
                rhs[..index].trim(),
                Some(rhs[index + 1..rhs.len() - 1].trim()),
            )
        }
        None => (rhs, None),
    };
    let kind = match base {
        "bool" => ArgKind::Bool,
        "int" | "integer" => {
            let (min, max) = parse_int_range(range, lit.span())?;
            ArgKind::Int { min, max }
        }
        "float" => {
            let (min, max) = parse_f32_range(range, lit.span())?;
            ArgKind::Float { min, max }
        }
        "double" => {
            let (min, max) = parse_f64_range(range, lit.span())?;
            ArgKind::Double { min, max }
        }
        "word" => ArgKind::Word,
        "quoted" | "string" => ArgKind::QuotedString,
        "greedy" => ArgKind::GreedyString,
        "selector" => ArgKind::EntitySelector,
        "pos" | "block_pos" | "blockposition" => ArgKind::BlockPosition,
        "angle" => ArgKind::Angle,
        "gamemode" => ArgKind::GameMode,
        "key" => ArgKind::NamespacedKey,
        "time" | "ticks" => ArgKind::TimeTicks,
        "color" => ArgKind::Color,
        other => {
            return Err(syn::Error::new(
                lit.span(),
                format!("unknown argument type `{other}`"),
            ));
        }
    };
    if range.is_some()
        && !matches!(
            kind,
            ArgKind::Int { .. } | ArgKind::Float { .. } | ArgKind::Double { .. }
        )
    {
        return Err(syn::Error::new(
            lit.span(),
            format!("argument type `{base}` does not accept a range"),
        ));
    }
    Ok(ArgDecl {
        field,
        name: name.to_owned(),
        optional,
        kind,
    })
}

fn split_range(range: Option<&str>, span: proc_macro2::Span) -> Result<Option<(&str, &str)>> {
    let Some(range) = range else {
        return Ok(None);
    };
    for sep in ["..", ":", ","] {
        if let Some((min, max)) = range.split_once(sep) {
            return Ok(Some((min.trim(), max.trim())));
        }
    }
    Err(syn::Error::new(span, "range must look like `min..max`"))
}

fn parse_int_range(range: Option<&str>, span: proc_macro2::Span) -> Result<(i32, i32)> {
    match split_range(range, span)? {
        Some((min, max)) => {
            let min = min
                .parse::<i32>()
                .map_err(|_| syn::Error::new(span, format!("invalid integer bound `{min}`")))?;
            let max = max
                .parse::<i32>()
                .map_err(|_| syn::Error::new(span, format!("invalid integer bound `{max}`")))?;
            if min > max {
                return Err(syn::Error::new(
                    span,
                    format!("integer range {min}..{max} is empty"),
                ));
            }
            Ok((min, max))
        }
        None => Ok((i32::MIN, i32::MAX)),
    }
}

fn parse_f32_range(range: Option<&str>, span: proc_macro2::Span) -> Result<(f32, f32)> {
    match split_range(range, span)? {
        Some((min, max)) => {
            let min = min
                .parse::<f32>()
                .map_err(|_| syn::Error::new(span, format!("invalid numeric bound `{min}`")))?;
            let max = max
                .parse::<f32>()
                .map_err(|_| syn::Error::new(span, format!("invalid numeric bound `{max}`")))?;
            if !min.is_finite() || !max.is_finite() || min > max {
                return Err(syn::Error::new(
                    span,
                    format!("invalid numeric range {min}..{max}"),
                ));
            }
            Ok((min, max))
        }
        None => Ok((f32::MIN, f32::MAX)),
    }
}

fn parse_f64_range(range: Option<&str>, span: proc_macro2::Span) -> Result<(f64, f64)> {
    match split_range(range, span)? {
        Some((min, max)) => {
            let min = min
                .parse::<f64>()
                .map_err(|_| syn::Error::new(span, format!("invalid numeric bound `{min}`")))?;
            let max = max
                .parse::<f64>()
                .map_err(|_| syn::Error::new(span, format!("invalid numeric bound `{max}`")))?;
            if !min.is_finite() || !max.is_finite() || min > max {
                return Err(syn::Error::new(
                    span,
                    format!("invalid numeric range {min}..{max}"),
                ));
            }
            Ok((min, max))
        }
        None => Ok((f64::MIN, f64::MAX)),
    }
}

impl ArgKind {
    fn rust_type(&self) -> TokenStream {
        match self {
            Self::Bool => quote! { bool },
            Self::Int { .. } => quote! { i32 },
            Self::Float { .. } => quote! { f32 },
            Self::Double { .. } => quote! { f64 },
            Self::Word | Self::QuotedString | Self::GreedyString => {
                quote! { ::std::string::String }
            }
            Self::EntitySelector => quote! { ::sunrise_plugin_sdk::brigadier::EntitySelector },
            Self::BlockPosition => quote! { ::sunrise_plugin_sdk::brigadier::BlockPositionArg },
            Self::Angle => quote! { ::sunrise_plugin_sdk::brigadier::CoordAxis },
            Self::GameMode => quote! { ::sunrise_plugin_sdk::world_services::GameMode },
            Self::NamespacedKey => quote! { ::sunrise_plugin_sdk::pdc::NamespacedKey },
            Self::TimeTicks => quote! { u64 },
            Self::Color => quote! { ::sunrise_plugin_sdk::component::TextColor },
        }
    }

    fn arg_type(&self) -> TokenStream {
        match self {
            Self::Bool => quote! { ::sunrise_plugin_sdk::brigadier::ArgumentType::Bool },
            Self::Int { min, max } => quote! {
                ::sunrise_plugin_sdk::brigadier::ArgumentType::Integer { min: #min, max: #max }
            },
            Self::Float { min, max } => quote! {
                ::sunrise_plugin_sdk::brigadier::ArgumentType::Float { min: #min, max: #max }
            },
            Self::Double { min, max } => quote! {
                ::sunrise_plugin_sdk::brigadier::ArgumentType::Double { min: #min, max: #max }
            },
            Self::Word => quote! { ::sunrise_plugin_sdk::brigadier::ArgumentType::Word },
            Self::QuotedString => {
                quote! { ::sunrise_plugin_sdk::brigadier::ArgumentType::QuotedString }
            }
            Self::GreedyString => {
                quote! { ::sunrise_plugin_sdk::brigadier::ArgumentType::GreedyString }
            }
            Self::EntitySelector => {
                quote! { ::sunrise_plugin_sdk::brigadier::ArgumentType::EntitySelector }
            }
            Self::BlockPosition => {
                quote! { ::sunrise_plugin_sdk::brigadier::ArgumentType::BlockPosition }
            }
            Self::Angle => quote! { ::sunrise_plugin_sdk::brigadier::ArgumentType::Angle },
            Self::GameMode => quote! { ::sunrise_plugin_sdk::brigadier::ArgumentType::GameMode },
            Self::NamespacedKey => {
                quote! { ::sunrise_plugin_sdk::brigadier::ArgumentType::NamespacedKey }
            }
            Self::TimeTicks => {
                quote! { ::sunrise_plugin_sdk::brigadier::ArgumentType::TimeTicks }
            }
            Self::Color => quote! { ::sunrise_plugin_sdk::brigadier::ArgumentType::Color },
        }
    }

    fn getter(&self, name_lit: &LitStr) -> TokenStream {
        match self {
            Self::Bool => quote! { __parsed.get_bool(#name_lit) },
            Self::Int { .. } => quote! { __parsed.get_i32(#name_lit) },
            Self::Float { .. } => quote! { __parsed.get_f32(#name_lit) },
            Self::Double { .. } => quote! { __parsed.get_f64(#name_lit) },
            Self::Word | Self::QuotedString | Self::GreedyString => {
                quote! { __parsed.get_str(#name_lit) }
            }
            Self::EntitySelector => quote! { __parsed.get_selector(#name_lit) },
            Self::BlockPosition => quote! { __parsed.get_block_pos(#name_lit) },
            Self::Angle => quote! { __parsed.get_angle(#name_lit) },
            Self::GameMode => quote! { __parsed.get_game_mode(#name_lit) },
            Self::NamespacedKey => quote! { __parsed.get_key(#name_lit) },
            Self::TimeTicks => quote! { __parsed.get_time_ticks(#name_lit) },
            Self::Color => quote! { __parsed.get_color(#name_lit) },
        }
    }
}

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let cfg = syn::parse2::<CommandAttr>(attr)?.cfg;
    let function = syn::parse2::<ItemFn>(item)?;
    let sig = &function.sig;
    if sig.asyncness.is_some()
        || sig.constness.is_some()
        || !matches!(sig.safety, syn::Safety::Default)
        || sig.abi.is_some()
        || sig.variadic.is_some()
    {
        return Err(syn::Error::new(
            sig.span(),
            "`#[command]` supports only plain synchronous functions",
        ));
    }
    if sig.inputs.len() != 4 {
        return Err(syn::Error::new(
            sig.span(),
            "command handlers take `(Arc<State>, &CommandContext<'_>, &mut dyn ServerContext, &mut dyn MessageSink)`",
        ));
    }
    let mut params = sig.inputs.iter();
    let Some(first) = params.next() else {
        return Err(syn::Error::new(sig.span(), "missing command parameters"));
    };
    let FnArg::Typed(first) = first else {
        return Err(syn::Error::new(
            sig.span(),
            "command must be a free function",
        ));
    };
    if !matches!(&*first.pat, Pat::Ident(pat) if pat.by_ref.is_none() && pat.subpat.is_none()) {
        return Err(syn::Error::new_spanned(
            &first.pat,
            "command's first parameter must be a simple binding",
        ));
    }
    let state_ty = extract_arc_state(&first.ty)?;
    for (index, param) in params.enumerate() {
        let FnArg::Typed(param) = param else {
            return Err(syn::Error::new(
                sig.span(),
                "command must be a free function",
            ));
        };
        let Type::Reference(_) = &*param.ty else {
            return Err(syn::Error::new_spanned(
                &param.ty,
                format!("command parameter {} must be a reference", index + 2),
            ));
        };
    }
    let ReturnType::Type(_, return_ty) = &sig.output else {
        return Err(syn::Error::new(
            sig.span(),
            "command handlers must return `CommandResult`",
        ));
    };
    let returns_command_result = match &**return_ty {
        Type::Path(path) => path
            .path
            .segments
            .last()
            .is_some_and(|seg| seg.ident == "CommandResult"),
        _ => false,
    };
    if !returns_command_result {
        return Err(syn::Error::new_spanned(
            return_ty,
            "command handlers must return `CommandResult`",
        ));
    }

    let fn_ident = &sig.ident;
    let vis = &function.vis;
    let spec_ident = format_ident!("{}_spec", fn_ident);
    let extract_ident = format_ident!("{}_extract", fn_ident);
    let register_ident = format_ident!("register_{}", fn_ident);
    let args_ident = format_ident!("{}Args", camel_case(fn_ident));

    let cmd_name = &cfg.name;
    let mut calls = Vec::new();
    if let Some(permission) = &cfg.permission {
        calls.push(quote! { .permission(#permission) });
    }
    if let Some(description) = &cfg.description {
        calls.push(quote! { .description(#description) });
    }
    if let Some(usage) = &cfg.usage {
        calls.push(quote! { .usage(#usage) });
    }
    for alias in &cfg.aliases {
        calls.push(quote! { .alias(#alias) });
    }
    for arg in &cfg.args {
        let name_lit = LitStr::new(&arg.name, arg.field.span());
        let ctor = if arg.optional {
            quote! { optional }
        } else {
            quote! { required }
        };
        let arg_type = arg.kind.arg_type();
        calls.push(quote! {
            .arg(
                ::sunrise_plugin_sdk::command::ArgSpec::#ctor(#name_lit)
                    .with_type(#arg_type)
            )
        });
    }

    let mut field_defs = Vec::new();
    let mut field_inits = Vec::new();
    for arg in &cfg.args {
        let field = &arg.field;
        let rust_type = arg.kind.rust_type();
        let full_type = if arg.optional {
            quote! { ::std::option::Option<#rust_type> }
        } else {
            rust_type
        };
        field_defs.push(quote! { pub #field: #full_type });
        let name_lit = LitStr::new(&arg.name, field.span());
        let getter = arg.kind.getter(&name_lit);
        let init = if arg.optional {
            match arg.kind {
                ArgKind::Word | ArgKind::QuotedString | ArgKind::GreedyString => {
                    quote! { #getter.map(::std::string::String::from) }
                }
                ArgKind::EntitySelector | ArgKind::NamespacedKey => {
                    quote! { #getter.cloned() }
                }
                _ => quote! { #getter },
            }
        } else {
            let missing = quote! {
                ::sunrise_plugin_sdk::error::SdkError::InvalidArgument(
                    ::std::format!("missing or invalid argument `{}`", #name_lit)
                )
            };
            match arg.kind {
                ArgKind::Word | ArgKind::QuotedString | ArgKind::GreedyString => {
                    quote! { ::std::string::String::from(#getter.ok_or_else(|| #missing)?) }
                }
                ArgKind::EntitySelector | ArgKind::NamespacedKey => {
                    quote! { #getter.cloned().ok_or_else(|| #missing)? }
                }
                _ => quote! { #getter.ok_or_else(|| #missing)? },
            }
        };
        field_inits.push(quote! { #field: #init });
    }

    let parsed_binding = if cfg.args.is_empty() {
        quote! {}
    } else {
        quote! { let __parsed = _ctx.parsed(); }
    };

    Ok(quote! {
        #function

        #[derive(Debug, Clone)]
        #vis struct #args_ident {
            #(#field_defs),*
        }

        #[must_use]
        #vis fn #spec_ident() -> ::sunrise_plugin_sdk::command::CommandSpec {
            ::sunrise_plugin_sdk::command::CommandSpec::new(#cmd_name)
                #(#calls)*
        }

        #vis fn #extract_ident(
            _ctx: &::sunrise_plugin_sdk::command::CommandContext<'_>,
        ) -> ::sunrise_plugin_sdk::error::SdkResult<#args_ident> {
            #parsed_binding
            ::std::result::Result::Ok(#args_ident {
                #(#field_inits),*
            })
        }

        #vis fn #register_ident(
            __ctx: &mut ::sunrise_plugin_sdk::manager::PluginContext<'_>,
            __state: ::std::sync::Arc<#state_ty>,
        ) -> ::sunrise_plugin_sdk::error::SdkResult<()> {
            __ctx.register_command(
                #spec_ident(),
                ::std::boxed::Box::new(move |__command_ctx, __server, __sink| {
                    #fn_ident(
                        ::std::sync::Arc::clone(&__state),
                        __command_ctx,
                        __server,
                        __sink,
                    )
                }),
            )
        }
    })
}

struct CommandAttr {
    cfg: CommandConfig,
}

impl syn::parse::Parse for CommandAttr {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        Ok(Self {
            cfg: parse_command_config(input)?,
        })
    }
}
