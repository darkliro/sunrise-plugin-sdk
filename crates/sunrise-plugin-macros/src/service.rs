use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::ParseStream;
use syn::{Ident, Item, LitStr, Result, Token};

struct ServiceConfig {
    id: LitStr,
    version: LitStr,
    description: Option<LitStr>,
    required: Option<bool>,
}

fn parse_config(input: ParseStream<'_>) -> Result<ServiceConfig> {
    let mut id = if input.peek(LitStr) {
        let lit = input.parse::<LitStr>()?;
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
        Some(lit)
    } else {
        None
    };
    let mut version = None;
    let mut description = None;
    let mut required = None;
    while !input.is_empty() {
        let key = input.parse::<Ident>()?;
        input.parse::<Token![=]>()?;
        match key.to_string().as_str() {
            "id" => {
                if id.is_some() {
                    return Err(syn::Error::new(
                        key.span(),
                        "service id was specified twice",
                    ));
                }
                id = Some(input.parse()?);
            }
            "version" => version = Some(input.parse()?),
            "description" => description = Some(input.parse()?),
            "required" => {
                let value = input.parse::<syn::LitBool>()?;
                required = Some(value.value());
            }
            other => {
                return Err(syn::Error::new(
                    key.span(),
                    format!("unknown `#[service]` option `{other}`"),
                ));
            }
        }
        if input.is_empty() {
            break;
        }
        input.parse::<Token![,]>()?;
    }
    let Some(id) = id else {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            "`#[service]` requires `id = \"...\"`",
        ));
    };
    let Some(version) = version else {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            "`#[service]` requires `version = \"...\"`",
        ));
    };
    if id.value().trim().is_empty() {
        return Err(syn::Error::new(id.span(), "service id must not be empty"));
    }
    Ok(ServiceConfig {
        id,
        version,
        description,
        required,
    })
}

fn parse_version(lit: &LitStr) -> Result<(u16, u16)> {
    let raw = lit.value();
    let core = raw.split(['-', '+']).next().unwrap_or(raw.as_str());
    let mut parts = core.split('.');
    let major_str = parts
        .next()
        .ok_or_else(|| syn::Error::new(lit.span(), "version must look like `major.minor`"))?;
    let minor_str = parts
        .next()
        .ok_or_else(|| syn::Error::new(lit.span(), "version must look like `major.minor`"))?;
    if parts.next().is_some() && parts.next().is_some() {
        return Err(syn::Error::new(
            lit.span(),
            "version must look like `major.minor` or `major.minor.patch`",
        ));
    }
    let major = major_str
        .parse::<u16>()
        .map_err(|_| syn::Error::new(lit.span(), "invalid major version"))?;
    let minor = minor_str
        .parse::<u16>()
        .map_err(|_| syn::Error::new(lit.span(), "invalid minor version"))?;
    Ok((major, minor))
}

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let cfg = syn::parse2::<ServiceAttr>(attr)?.cfg;
    let item = syn::parse2::<Item>(item)?;
    let (ident, generics) = match &item {
        Item::Struct(item) => (&item.ident, &item.generics),
        Item::Enum(item) => (&item.ident, &item.generics),
        _ => {
            return Err(syn::Error::new_spanned(
                &item,
                "`#[service]` must be applied to a struct or enum",
            ));
        }
    };
    if !generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            generics,
            "`#[service]` does not support generic service types",
        ));
    }
    let (major, minor) = parse_version(&cfg.version)?;
    let id = &cfg.id;
    let version = &cfg.version;
    let mut calls = Vec::new();
    if let Some(description) = &cfg.description {
        calls.push(quote! { .with_description(#description) });
    }
    if let Some(required) = cfg.required {
        calls.push(quote! { .with_required(#required) });
    }

    Ok(quote! {
        #item

        impl #ident {
            pub const SERVICE_ID: &'static str = #id;
            pub const SERVICE_VERSION: &'static str = #version;

            #[must_use]
            pub fn service_contract(
                provider: impl ::std::convert::Into<::std::string::String>,
            ) -> ::sunrise_plugin_sdk::ops::ServiceContract {
                ::sunrise_plugin_sdk::ops::ServiceContract::new(Self::SERVICE_ID, provider)
                    .with_api_version(::sunrise_plugin_sdk::plugin::ApiVersion::new(#major, #minor))
                    #(#calls)*
            }
        }
    })
}

struct ServiceAttr {
    cfg: ServiceConfig,
}

impl syn::parse::Parse for ServiceAttr {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        Ok(Self {
            cfg: parse_config(input)?,
        })
    }
}
