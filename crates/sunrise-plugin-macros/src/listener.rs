use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{FnArg, Ident, ItemFn, Pat, Result, ReturnType, Token, Type};

use crate::util::{extract_arc_state, parse_priority};

struct ListenerConfig {
    priority: String,
    ignore_cancelled: bool,
}

fn parse_config(input: ParseStream<'_>) -> Result<ListenerConfig> {
    let mut cfg = ListenerConfig {
        priority: "normal".to_owned(),
        ignore_cancelled: false,
    };
    while !input.is_empty() {
        let key = input.parse::<Ident>()?;
        match key.to_string().as_str() {
            "priority" => {
                input.parse::<Token![=]>()?;
                cfg.priority = parse_priority(input)?;
            }
            "ignore_cancelled" => {
                if input.peek(Token![=]) {
                    input.parse::<Token![=]>()?;
                    let value = input.parse::<syn::LitBool>()?;
                    cfg.ignore_cancelled = value.value();
                } else {
                    cfg.ignore_cancelled = true;
                }
            }
            other => {
                return Err(syn::Error::new(
                    key.span(),
                    format!("unknown `#[listener]` option `{other}`"),
                ));
            }
        }
        if input.is_empty() {
            break;
        }
        input.parse::<Token![,]>()?;
    }
    Ok(cfg)
}

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let cfg = syn::parse2::<ListenerAttr>(attr)?.cfg;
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
            "`#[listener]` supports only plain synchronous functions",
        ));
    }
    if !matches!(sig.output, ReturnType::Default) {
        return Err(syn::Error::new_spanned(
            &sig.output,
            "listener functions must return `()`",
        ));
    }

    let mut params = sig.inputs.iter();
    let first = params
        .next()
        .ok_or_else(|| syn::Error::new(sig.span(), "listener needs at least two parameters"))?;
    let second = params
        .next()
        .ok_or_else(|| syn::Error::new(sig.span(), "listener needs at least two parameters"))?;
    let third = params.next();
    if params.next().is_some() {
        return Err(syn::Error::new(
            sig.span(),
            "listener accepts at most three parameters",
        ));
    }

    let (state_ty, event_ty, event_is_mut, has_server) =
        validate_params(first, second, third, sig.span())?;

    let fn_ident = &sig.ident;
    let vis = &function.vis;
    let helper_ident = format_ident!("register_{}", fn_ident);
    let priority_variant = match cfg.priority.as_str() {
        "lowest" => quote! { Lowest },
        "low" => quote! { Low },
        "normal" => quote! { Normal },
        "high" => quote! { High },
        "highest" => quote! { Highest },
        _ => quote! { Monitor },
    };
    let event_arg = if event_is_mut {
        quote! { __event }
    } else {
        quote! { &*__event }
    };
    let server_arg = if has_server {
        quote! { , __server }
    } else {
        quote! {}
    };
    let call = quote! {
        #fn_ident(::std::sync::Arc::clone(&__state), #event_arg #server_arg)
    };
    let body = if cfg.ignore_cancelled {
        quote! {
            __ctx.subscribe_cancellable::<#event_ty>(
                ::sunrise_plugin_sdk::event::EventPriority::#priority_variant,
                true,
                move |__event, __server| {
                    let _ = __server;
                    #call;
                },
            )
        }
    } else {
        quote! {
            __ctx.subscribe::<#event_ty>(
                ::sunrise_plugin_sdk::event::EventPriority::#priority_variant,
                move |__event, __server| {
                    let _ = __server;
                    #call;
                },
            )
        }
    };

    Ok(quote! {
        #function

        #vis fn #helper_ident(
            __ctx: &mut ::sunrise_plugin_sdk::manager::PluginContext<'_>,
            __state: ::std::sync::Arc<#state_ty>,
        ) -> ::sunrise_plugin_sdk::event::SubscriptionId {
            #body
        }
    })
}

fn validate_params(
    first: &FnArg,
    second: &FnArg,
    third: Option<&FnArg>,
    span: proc_macro2::Span,
) -> Result<(Type, Type, bool, bool)> {
    let FnArg::Typed(first) = first else {
        return Err(syn::Error::new(span, "listener must be a free function"));
    };
    if !matches!(&*first.pat, Pat::Ident(pat) if pat.by_ref.is_none() && pat.subpat.is_none()) {
        return Err(syn::Error::new_spanned(
            &first.pat,
            "listener's first parameter must be a simple binding",
        ));
    }
    let state_ty = extract_arc_state(&first.ty)?;

    let FnArg::Typed(second) = second else {
        return Err(syn::Error::new(span, "listener must be a free function"));
    };
    let Type::Reference(event_ref) = &*second.ty else {
        return Err(syn::Error::new_spanned(
            &second.ty,
            "listener's second parameter must be `&mut Event`",
        ));
    };
    let event_ty = (*event_ref.elem).clone();
    let event_is_mut = event_ref.mutability.is_some();

    let mut has_server = false;
    if let Some(third) = third {
        let FnArg::Typed(third) = third else {
            return Err(syn::Error::new(span, "listener must be a free function"));
        };
        let Type::Reference(server_ref) = &*third.ty else {
            return Err(syn::Error::new_spanned(
                &third.ty,
                "listener's third parameter must be `&mut dyn ServerContext`",
            ));
        };
        if server_ref.mutability.is_none() {
            return Err(syn::Error::new_spanned(
                &third.ty,
                "listener's third parameter must be `&mut dyn ServerContext`",
            ));
        }
        has_server = true;
    }
    Ok((state_ty, event_ty, event_is_mut, has_server))
}

struct ListenerAttr {
    cfg: ListenerConfig,
}

impl syn::parse::Parse for ListenerAttr {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        Ok(Self {
            cfg: parse_config(input)?,
        })
    }
}
