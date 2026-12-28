use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::ParseStream;
use syn::{Ident, ItemStruct, LitInt, LitStr, Result, Token, parenthesized};

use crate::util::parse_string_list;

struct PluginConfig {
    name: Option<LitStr>,
    version: Option<LitStr>,
    authors: Vec<LitStr>,
    soft_depends: Vec<LitStr>,
    depends: Vec<LitStr>,
    api_version: Option<(u16, u16)>,
    threading: Option<String>,
}

impl syn::parse::Parse for PluginConfig {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut cfg = Self {
            name: None,
            version: None,
            authors: Vec::new(),
            soft_depends: Vec::new(),
            depends: Vec::new(),
            api_version: None,
            threading: None,
        };
        if input.peek(LitStr) {
            cfg.name = Some(input.parse()?);
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        while !input.is_empty() {
            let key = input.parse::<Ident>()?;
            input.parse::<Token![=]>()?;
            match key.to_string().as_str() {
                "name" => cfg.name = Some(input.parse()?),
                "version" => cfg.version = Some(input.parse()?),
                "authors" => cfg.authors = parse_string_list(input)?,
                "soft_depends" => cfg.soft_depends = parse_string_list(input)?,
                "depends" => cfg.depends = parse_string_list(input)?,
                "api_version" => {
                    let content;
                    parenthesized!(content in input);
                    let major = content.parse::<LitInt>()?.base10_parse::<u16>()?;
                    content.parse::<Token![,]>()?;
                    let minor = content.parse::<LitInt>()?.base10_parse::<u16>()?;
                    if !content.is_empty() {
                        return Err(content.error("expected `(major, minor)`"));
                    }
                    cfg.api_version = Some((major, minor));
                }
                "threading" => {
                    let ident = if input.peek(LitStr) {
                        let lit = input.parse::<LitStr>()?;
                        syn::parse_str::<Ident>(&lit.value()).map_err(|_| {
                            syn::Error::new(
                                lit.span(),
                                "threading must be `serialized` or `concurrent`",
                            )
                        })?
                    } else {
                        input.parse::<Ident>()?
                    };
                    let value = ident.to_string().to_ascii_lowercase();
                    if value != "serialized" && value != "concurrent" {
                        return Err(syn::Error::new(
                            ident.span(),
                            "threading must be `serialized` or `concurrent`",
                        ));
                    }
                    cfg.threading = Some(value);
                }
                other => {
                    return Err(syn::Error::new(
                        key.span(),
                        format!("unknown `#[plugin]` option `{other}`"),
                    ));
                }
            }
            if input.is_empty() {
                break;
            }
            input.parse::<Token![,]>()?;
        }
        if let Some(name) = &cfg.name
            && name.value().is_empty()
        {
            return Err(syn::Error::new(
                name.span(),
                "plugin name must not be empty",
            ));
        }
        if let Some(version) = &cfg.version
            && version.value().is_empty()
        {
            return Err(syn::Error::new(
                version.span(),
                "plugin version must not be empty",
            ));
        }
        Ok(cfg)
    }
}

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let cfg = syn::parse2::<PluginConfig>(attr)?;
    let item = syn::parse2::<ItemStruct>(item)?;
    if !item.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &item.generics,
            "`#[plugin]` does not support generic plugin types",
        ));
    }
    let ident = &item.ident;
    let name = match cfg.name {
        Some(lit) => quote! { #lit },
        None => {
            let name = ident.to_string();
            quote! { #name }
        }
    };
    let version = match cfg.version {
        Some(lit) => quote! { #lit },
        None => quote! { ::std::env!("CARGO_PKG_VERSION") },
    };
    let authors = if cfg.authors.is_empty() {
        quote! { ::std::vec::Vec::new() }
    } else {
        let authors = &cfg.authors;
        quote! { ::std::vec![#(::std::string::String::from(#authors)),*] }
    };
    let soft_depends = if cfg.soft_depends.is_empty() {
        quote! { ::std::vec::Vec::new() }
    } else {
        let soft_depends = &cfg.soft_depends;
        quote! { ::std::vec![#(::std::string::String::from(#soft_depends)),*] }
    };
    let depends = if cfg.depends.is_empty() {
        quote! { ::std::vec::Vec::new() }
    } else {
        let depends = &cfg.depends;
        quote! { ::std::vec![#(::std::string::String::from(#depends)),*] }
    };
    let threading = match cfg.threading.as_deref() {
        Some("concurrent") => quote! { ::sunrise_plugin_sdk::plugin::ThreadingMode::Concurrent },
        Some(_) => quote! { ::sunrise_plugin_sdk::plugin::ThreadingMode::Serialized },
        None => quote! { ::sunrise_plugin_sdk::plugin::ThreadingMode::default() },
    };
    let api_version = match cfg.api_version {
        Some((major, minor)) => {
            quote! { ::sunrise_plugin_sdk::plugin::ApiVersion::new(#major, #minor) }
        }
        None => quote! { ::sunrise_plugin_sdk::plugin::CURRENT_API_VERSION },
    };

    Ok(quote! {
        #item

        impl #ident {
            #[must_use]
            pub fn plugin_meta() -> ::sunrise_plugin_sdk::plugin::PluginMeta {
                let mut meta = ::sunrise_plugin_sdk::plugin::PluginMeta::new(#name, #version);
                meta.authors = #authors;
                meta.soft_depends = #soft_depends;
                meta.threading = #threading;
                meta.api_version = ::std::option::Option::Some(#api_version);
                meta
            }

            #[must_use]
            pub fn plugin_depends() -> &'static [::std::string::String] {
                static DEPENDS: ::std::sync::OnceLock<::std::vec::Vec<::std::string::String>> =
                    ::std::sync::OnceLock::new();
                DEPENDS.get_or_init(|| #depends)
            }
        }

        impl ::sunrise_plugin_sdk::manager::Plugin for #ident {
            fn meta(&self) -> &::sunrise_plugin_sdk::plugin::PluginMeta {
                static META: ::std::sync::OnceLock<::sunrise_plugin_sdk::plugin::PluginMeta> =
                    ::std::sync::OnceLock::new();
                META.get_or_init(Self::plugin_meta)
            }

            fn depends(&self) -> &[::std::string::String] {
                Self::plugin_depends()
            }
        }
    })
}
