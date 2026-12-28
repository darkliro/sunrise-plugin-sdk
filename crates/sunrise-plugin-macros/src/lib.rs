//! Procedural macros for `sunrise-plugin-sdk` plugins.
//!
//! All listener and command helpers take an explicit `Arc<State>` rather than hiding shared state
//! behind a mutex or `&mut self`.

#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used)]

mod command;
mod listener;
mod plugin;
mod service;
mod util;

use proc_macro::TokenStream;

/// Generates `PluginMeta` and a `Plugin` impl for a plugin struct.
///
/// Accepts optional `name`, `version`, `authors`, `soft_depends`, `depends`, `api_version = (major,
/// minor)` and `threading = serialized|concurrent`.
#[proc_macro_attribute]
pub fn plugin(attr: TokenStream, item: TokenStream) -> TokenStream {
    match plugin::expand(attr.into(), item.into()) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

/// Generates a typed listener registration helper for a free function taking `Arc<State>` and the
/// event by reference.
///
/// Supports `priority = lowest|low|normal|high|highest|monitor` and `ignore_cancelled`.
#[proc_macro_attribute]
pub fn listener(attr: TokenStream, item: TokenStream) -> TokenStream {
    match listener::expand(attr.into(), item.into()) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

/// Generates a `CommandSpec` builder, a typed argument extractor and a registration helper for a
/// command handler function.
///
/// Accepts a positional command name plus optional `permission`, `description`, `usage`, `aliases`
/// and `args` declarations such as `amount:int(1..64)` or `target?:word`.
#[proc_macro_attribute]
pub fn command(attr: TokenStream, item: TokenStream) -> TokenStream {
    match command::expand(attr.into(), item.into()) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

/// Generates a `ServiceContract` descriptor for a service struct or enum.
///
/// Requires `id` and `version = "major.minor[.patch]"`; accepts optional `description` and
/// `required`.
#[proc_macro_attribute]
pub fn service(attr: TokenStream, item: TokenStream) -> TokenStream {
    match service::expand(attr.into(), item.into()) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[cfg(test)]
mod tests {
    use quote::quote;

    fn expect_ok(result: syn::Result<proc_macro2::TokenStream>, needle: &str) {
        let tokens = match result {
            Ok(tokens) => tokens.to_string(),
            Err(error) => panic!("expected success, got: {error}"),
        };
        assert!(
            tokens.contains(needle),
            "expected expansion to contain `{needle}`, got:\n{tokens}"
        );
    }

    fn expect_err(result: syn::Result<proc_macro2::TokenStream>, needle: &str) {
        let error = match result {
            Ok(_) => panic!("expected an error containing `{needle}`"),
            Err(error) => error.to_string(),
        };
        assert!(
            error.contains(needle),
            "expected error containing `{needle}`, got: {error}"
        );
    }

    #[test]
    fn plugin_expansion_supports_defaults_and_full_metadata() {
        expect_ok(
            crate::plugin::expand(quote! {}, quote! { struct Plain; }),
            "plugin_meta",
        );
        expect_ok(
            crate::plugin::expand(
                quote! {
                    name = "economy",
                    version = "1.2.0",
                    authors = ["Arthur"],
                    soft_depends = ["vault"],
                    depends = ["core"],
                    api_version = (8, 2),
                    threading = concurrent,
                },
                quote! { struct Economy; },
            ),
            "impl :: sunrise_plugin_sdk :: manager :: Plugin for Economy",
        );
    }

    #[test]
    fn plugin_expansion_rejects_invalid_attributes_and_generics() {
        expect_err(
            crate::plugin::expand(quote! { unknown = "x" }, quote! { struct P; }),
            "unknown `#[plugin]` option",
        );
        expect_err(
            crate::plugin::expand(quote! { name = "" }, quote! { struct P; }),
            "plugin name must not be empty",
        );
        expect_err(
            crate::plugin::expand(quote! {}, quote! { struct P<T>(T); }),
            "does not support generic",
        );
    }

    #[test]
    fn listener_expansion_builds_subscription_helpers() {
        expect_ok(
            crate::listener::expand(
                quote! { priority = high, ignore_cancelled },
                quote! {
                    fn on_join(state: std::sync::Arc<State>, event: &mut JoinEvent) {}
                },
            ),
            "register_on_join",
        );
        expect_ok(
            crate::listener::expand(
                quote! { priority = "monitor" },
                quote! {
                    fn on_leave(
                        state: Arc<State>,
                        event: &LeaveEvent,
                        server: &mut dyn ServerContext,
                    ) {}
                },
            ),
            "EventPriority :: Monitor",
        );
    }

    #[test]
    fn listener_expansion_rejects_bad_signatures_and_attributes() {
        expect_err(
            crate::listener::expand(
                quote! {},
                quote! { fn on_join(state: &State, event: &mut JoinEvent) {} },
            ),
            "Arc<State>",
        );
        expect_err(
            crate::listener::expand(quote! {}, quote! { fn on_join(state: Arc<State>) {} }),
            "at least two parameters",
        );
        expect_err(
            crate::listener::expand(
                quote! {},
                quote! { fn on_join(state: Arc<State>, event: &mut JoinEvent) -> bool { true } },
            ),
            "must return `()`",
        );
        expect_err(
            crate::listener::expand(
                quote! { priority = extreme },
                quote! { fn on_join(state: Arc<State>, event: &mut JoinEvent) {} },
            ),
            "invalid priority",
        );
        expect_err(
            crate::listener::expand(
                quote! { bogus = true },
                quote! { fn on_join(state: Arc<State>, event: &mut JoinEvent) {} },
            ),
            "unknown `#[listener]` option",
        );
    }

    #[test]
    fn command_expansion_builds_spec_args_and_registration() {
        expect_ok(
            crate::command::expand(
                quote! {
                    "pay",
                    permission = "economy.pay",
                    description = "Pay a player",
                    usage = "/pay <target> <amount>",
                    aliases = ["p"],
                    args = ["target:word", "amount?:int(1..64)", "silent?:bool"],
                },
                quote! {
                    fn pay_cmd(
                        state: Arc<State>,
                        ctx: &CommandContext<'_>,
                        server: &mut dyn ServerContext,
                        sink: &mut dyn MessageSink,
                    ) -> CommandResult {
                        let _ = (state, ctx, server, sink);
                        CommandResult::Ok(None)
                    }
                },
            ),
            "PayCmdArgs",
        );
        expect_ok(
            crate::command::expand(
                quote! { "ping" },
                quote! {
                    fn ping(
                        state: Arc<State>,
                        ctx: &CommandContext<'_>,
                        server: &mut dyn ServerContext,
                        sink: &mut dyn MessageSink,
                    ) -> CommandResult {
                        let _ = (state, ctx, server, sink);
                        CommandResult::Ok(None)
                    }
                },
            ),
            "register_ping",
        );
    }

    #[test]
    fn command_expansion_rejects_invalid_attributes_and_signatures() {
        expect_err(
            crate::command::expand(
                quote! { permission = "x" },
                quote! {
                    fn ping(
                        state: Arc<State>,
                        ctx: &CommandContext<'_>,
                        server: &mut dyn ServerContext,
                        sink: &mut dyn MessageSink,
                    ) -> CommandResult { CommandResult::Ok(None) }
                },
            ),
            "requires a command name",
        );
        expect_err(
            crate::command::expand(
                quote! { "ping", args = ["count:int(10..1)"] },
                quote! {
                    fn ping(
                        state: Arc<State>,
                        ctx: &CommandContext<'_>,
                        server: &mut dyn ServerContext,
                        sink: &mut dyn MessageSink,
                    ) -> CommandResult { CommandResult::Ok(None) }
                },
            ),
            "empty",
        );
        expect_err(
            crate::command::expand(
                quote! { "ping", args = ["count:mystery"] },
                quote! {
                    fn ping(
                        state: Arc<State>,
                        ctx: &CommandContext<'_>,
                        server: &mut dyn ServerContext,
                        sink: &mut dyn MessageSink,
                    ) -> CommandResult { CommandResult::Ok(None) }
                },
            ),
            "unknown argument type",
        );
        expect_err(
            crate::command::expand(
                quote! { "ping" },
                quote! {
                    fn ping(
                        state: &State,
                        ctx: &CommandContext<'_>,
                        server: &mut dyn ServerContext,
                        sink: &mut dyn MessageSink,
                    ) -> CommandResult { CommandResult::Ok(None) }
                },
            ),
            "Arc<State>",
        );
        expect_err(
            crate::command::expand(
                quote! { "ping" },
                quote! {
                    fn ping(
                        state: Arc<State>,
                        ctx: &CommandContext<'_>,
                        server: &mut dyn ServerContext,
                        sink: &mut dyn MessageSink,
                    ) -> bool { true }
                },
            ),
            "return `CommandResult`",
        );
    }

    #[test]
    fn service_expansion_builds_contract_descriptor() {
        expect_ok(
            crate::service::expand(
                quote! {
                    id = "economy",
                    version = "1.2",
                    description = "Economy API",
                    required = true,
                },
                quote! { struct EconomyService; },
            ),
            "SERVICE_ID",
        );
        expect_ok(
            crate::service::expand(
                quote! { id = "economy", version = "8.2.0-rc.1" },
                quote! { enum EconomyService { A } },
            ),
            "ServiceContract",
        );
    }

    #[test]
    fn service_expansion_rejects_invalid_attributes_and_targets() {
        expect_err(
            crate::service::expand(quote! { version = "1.0" }, quote! { struct S; }),
            "requires `id",
        );
        expect_err(
            crate::service::expand(quote! { id = "s" }, quote! { struct S; }),
            "requires `version",
        );
        expect_err(
            crate::service::expand(quote! { id = "s", version = "x.2" }, quote! { struct S; }),
            "invalid major version",
        );
        expect_err(
            crate::service::expand(
                quote! { id = "s", version = "1.2" },
                quote! { fn not_a_type() {} },
            ),
            "struct or enum",
        );
        expect_err(
            crate::service::expand(
                quote! { id = "s", version = "1.2" },
                quote! { struct S<T>(T); },
            ),
            "does not support generic",
        );
    }
}
