//! `#[prism::export]` (D2, D12 and D13 of `rust-packages`): keeps the function and adds its C
//! shim and its binding record.
//!
//! The shim follows Prism's external convention: each parameter as `Parameter::Raw` of its
//! type, the call's location last, the result as `Return::Raw`. It calls the function inside
//! `catch_unwind` and raises a panic at the Prism call as its last action. The record is an
//! exported static in the section the compiler reads; every string in it is written here, and
//! each type code is the conversion trait's constant, which `rustc` evaluates, so that aliases
//! and paths are resolved by `rustc` and never by this macro. A type without a conversion is
//! `rustc`'s error at the type, naming it.

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::visit_mut::VisitMut;
use syn::{parse_macro_input, FnArg, ItemFn, Lifetime, Pat, ReturnType, Type, Visibility};

/// Exports a `pub fn` to Prism.
#[proc_macro_attribute]
pub fn export(attribute: TokenStream, item: TokenStream) -> TokenStream {
    let function = parse_macro_input!(item as ItemFn);
    if !attribute.is_empty() {
        let attribute = TokenStream2::from(attribute);
        return syn::Error::new(attribute.span(), "`#[prism::export]` takes no arguments")
            .to_compile_error()
            .into();
    }
    match expand(&function) {
        Ok(expansion) => quote!(#function #expansion).into(),
        Err(error) => {
            let error = error.to_compile_error();
            quote!(#function #error).into()
        }
    }
}

fn expand(function: &ItemFn) -> syn::Result<TokenStream2> {
    let signature = &function.sig;
    if !matches!(function.vis, Visibility::Public(_)) {
        return Err(syn::Error::new(
            signature.fn_token.span(),
            "an exported function must be `pub`",
        ));
    }
    let refuse = |span: Span, what: &str| {
        Err(syn::Error::new(
            span,
            format!(
                "`#[prism::export]` does not export {} in this version",
                what
            ),
        ))
    };
    if let Some(token) = &signature.asyncness {
        return refuse(token.span(), "an `async fn`");
    }
    if let Some(token) = &signature.unsafety {
        return refuse(token.span(), "an `unsafe fn`");
    }
    if let Some(abi) = &signature.abi {
        return refuse(abi.span(), "a function with an ABI");
    }
    if !signature.generics.params.is_empty() {
        if let Some(parameter) = signature.generics.type_params().next() {
            return refuse(parameter.span(), "a generic function");
        }
        if let Some(parameter) = signature.generics.const_params().next() {
            return refuse(parameter.span(), "a generic function");
        }
    }
    if let Some(variadic) = &signature.variadic {
        return refuse(variadic.span(), "a variadic function");
    }

    let rust_name = signature.ident.to_string();
    let rust_name = rust_name
        .strip_prefix("r#")
        .unwrap_or(&rust_name)
        .to_string();
    let crate_name = std::env::var("CARGO_CRATE_NAME").unwrap_or_else(|_| "crate".to_string());
    let shim = format_ident!("prism_export_{}__{}", crate_name, rust_name);
    let record = format_ident!("prism_record_{}__{}", crate_name, rust_name);
    let shim_symbol = shim.to_string();
    let prism_name = camel_case(&rust_name);

    let mut raws = Vec::new();
    let mut holds = Vec::new();
    let mut lends = Vec::new();
    let mut entries = Vec::new();
    let mut length = 6 + 1 + rust_name.len() + 1 + prism_name.len() + 1 + shim_symbol.len() + 1;
    for (index, input) in signature.inputs.iter().enumerate() {
        let FnArg::Typed(typed) = input else {
            return refuse(input.span(), "a method");
        };
        let name = match &*typed.pat {
            Pat::Ident(identifier) => {
                let name = identifier.ident.to_string();
                camel_case(name.strip_prefix("r#").unwrap_or(&name))
            }
            Pat::Wild(_) => format!("p{}", index),
            other => {
                return Err(syn::Error::new(
                    other.span(),
                    "an exported function's parameters are named by identifiers",
                ))
            }
        };
        let name = if name.is_empty() {
            format!("p{}", index)
        } else {
            name
        };
        length += 1 + name.len() + 1;
        let ty = static_lifetimes(&typed.ty);
        let span = typed.ty.span();
        let raw = format_ident!("__prism_p{}", index);
        let holder = format_ident!("__prism_h{}", index);
        raws.push(quote_spanned!(span=> #raw: <#ty as ::prism::__private::Parameter>::Raw));
        holds.push(quote_spanned!(span=>
            let mut #holder = unsafe { <#ty as ::prism::__private::Parameter>::hold(#raw) };
        ));
        lends.push(
            quote_spanned!(span=> <#ty as ::prism::__private::Parameter>::lend(&mut #holder)),
        );
        entries.push(quote_spanned!(span=> (#name, <#ty as ::prism::__private::Parameter>::TYPE)));
    }
    length += 1;
    let result = match &signature.output {
        ReturnType::Default => quote!(()),
        ReturnType::Type(_, ty) => {
            let ty = static_lifetimes(ty);
            quote_spanned!(ty.span()=> #ty)
        }
    };
    let function_name = &signature.ident;
    let section = quote! {
        #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,prism_meta"))]
        #[cfg_attr(not(target_vendor = "apple"), unsafe(link_section = "prism_meta"))]
    };
    Ok(quote! {
        #[doc(hidden)]
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn #shim(
            #(#raws,)*
            __prism_location: *const ::prism::__private::Location,
        ) -> <#result as ::prism::__private::Return>::Raw {
            let __prism_outcome = ::prism::__private::catch(move || {
                #(#holds)*
                let __prism_value: #result = #function_name(#(#lends),*);
                <#result as ::prism::__private::Return>::into_raw(__prism_value)
            });
            // SAFETY: the frame holds only the outcome's plain values when it raises.
            unsafe { ::prism::__private::finish(__prism_outcome, __prism_location) }
        }

        #[doc(hidden)]
        #[allow(non_upper_case_globals)]
        #[used]
        #[unsafe(no_mangle)]
        #section
        pub static #record: [u8; #length] = ::prism::__private::record::<#length>(
            #rust_name,
            #prism_name,
            #shim_symbol,
            &[#(#entries),*],
            <#result as ::prism::__private::Return>::TYPE,
        );
    })
}

/// `snake_case` as `camelCase`, leading underscores dropped: `add_all` is `addAll`.
fn camel_case(name: &str) -> String {
    let mut camel = String::with_capacity(name.len());
    let mut upper = false;
    for character in name.trim_start_matches('_').chars() {
        if character == '_' {
            upper = true;
        } else if upper {
            camel.extend(character.to_uppercase());
            upper = false;
        } else {
            camel.push(character);
        }
    }
    camel
}

/// `ty` with every lifetime `'static`, so that a `&str` parameter is named
/// `<&'static str as Parameter>` outside the function's own signature.
fn static_lifetimes(ty: &Type) -> Type {
    struct Static;
    impl VisitMut for Static {
        fn visit_type_reference_mut(&mut self, reference: &mut syn::TypeReference) {
            reference.lifetime = Some(Lifetime::new("'static", reference.and_token.span()));
            syn::visit_mut::visit_type_reference_mut(self, reference);
        }
        fn visit_lifetime_mut(&mut self, lifetime: &mut Lifetime) {
            *lifetime = Lifetime::new("'static", lifetime.span());
        }
    }
    let mut ty = ty.clone();
    Static.visit_type_mut(&mut ty);
    ty
}

#[cfg(test)]
mod tests {
    use super::camel_case;

    #[test]
    fn names_become_camel_case() {
        assert_eq!(camel_case("greet"), "greet");
        assert_eq!(camel_case("add_all"), "addAll");
        assert_eq!(camel_case("_unused_value"), "unusedValue");
        assert_eq!(camel_case("to_utf8_text"), "toUtf8Text");
    }
}
