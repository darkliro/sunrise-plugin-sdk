use proc_macro2::Span;
use syn::parse::ParseStream;
use syn::punctuated::Punctuated;
use syn::{Ident, LitStr, Result, Token, Type, bracketed};

pub(crate) fn extract_arc_state(ty: &Type) -> Result<Type> {
    let Type::Path(type_path) = ty else {
        return Err(syn::Error::new_spanned(
            ty,
            "first parameter must be `Arc<State>`",
        ));
    };
    let Some(segment) = type_path.path.segments.last() else {
        return Err(syn::Error::new_spanned(
            ty,
            "first parameter must be `Arc<State>`",
        ));
    };
    if segment.ident != "Arc" {
        return Err(syn::Error::new_spanned(
            ty,
            "first parameter must be `Arc<State>`",
        ));
    }
    let syn::PathArguments::AngleBracketed(args) = &segment.arguments else {
        return Err(syn::Error::new_spanned(
            ty,
            "first parameter must be `Arc<State>`",
        ));
    };
    let mut types = args.args.iter().filter_map(|arg| match arg {
        syn::GenericArgument::Type(inner) => Some(inner),
        _ => None,
    });
    let Some(inner) = types.next() else {
        return Err(syn::Error::new_spanned(
            ty,
            "first parameter must be `Arc<State>`",
        ));
    };
    if types.next().is_some() {
        return Err(syn::Error::new_spanned(
            ty,
            "first parameter must be `Arc<State>`",
        ));
    }
    Ok(inner.clone())
}

pub(crate) fn parse_string_list(input: ParseStream<'_>) -> Result<Vec<LitStr>> {
    if input.peek(syn::token::Bracket) {
        let content;
        bracketed!(content in input);
        let values = Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?;
        Ok(values.into_iter().collect())
    } else {
        Ok(vec![input.parse::<LitStr>()?])
    }
}

pub(crate) fn camel_case(ident: &Ident) -> String {
    let raw = ident.to_string();
    let mut out = String::with_capacity(raw.len());
    for part in raw.split('_') {
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() {
        out.push_str("Command");
    }
    out
}

pub(crate) fn parse_priority(input: ParseStream<'_>) -> Result<String> {
    let value = if input.peek(LitStr) {
        input.parse::<LitStr>()?.value()
    } else {
        let ident = input.parse::<Ident>()?;
        ident.to_string()
    };
    let canonical = value.to_ascii_lowercase();
    let allowed = ["lowest", "low", "normal", "high", "highest", "monitor"];
    if !allowed.contains(&canonical.as_str()) {
        return Err(syn::Error::new(
            Span::call_site(),
            format!(
                "invalid priority `{value}`; expected one of lowest, low, normal, high, highest, monitor"
            ),
        ));
    }
    Ok(canonical)
}
