//! `#[derive(Fieldset)]` for `walrs_validation_poc` (issue #376).
//!
//! Use it through `walrs_validation_poc`, which re-exports it and documents
//! the attributes. The macro generates what a hand-written `Fieldset` would
//! hold: one `Field` per attributed struct field, built once, plus `filter`
//! and `validate`.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::ext::IdentExt;
use syn::meta::ParseNestedMeta;
use syn::spanned::Spanned;
use syn::{
  Data, DeriveInput, Error, Expr, Fields, GenericArgument, LitBool, LitStr, Path, PathArguments,
  Result, Type, parse_macro_input,
};

/// See `walrs_validation_poc::Fieldset` (the derive) for the attributes.
#[proc_macro_derive(Fieldset, attributes(fieldset, field))]
pub fn derive_fieldset(input: TokenStream) -> TokenStream {
  expand(parse_macro_input!(input as DeriveInput))
    .unwrap_or_else(Error::into_compile_error)
    .into()
}

const INTS_AND_FLOATS: [&str; 14] = [
  "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32",
  "f64",
];

/// What kind of value a field holds, which decides its leaf type.
enum Kind {
  Str,
  Num(Type),
  List {
    item: Type,
    kind: Box<Kind>,
  },
  /// Any other type: its rule type comes from `Validatable`.
  Custom(Type),
}

impl Kind {
  fn of(ty: &Type) -> Self {
    if let Some(item) = generic_arg(ty, "Vec") {
      return Kind::List {
        item: item.clone(),
        kind: Box::new(Kind::of(item)),
      };
    }
    match last_ident(ty).as_deref() {
      Some("String") => Kind::Str,
      Some(name) if INTS_AND_FLOATS.contains(&name) => Kind::Num(ty.clone()),
      _ => Kind::Custom(ty.clone()),
    }
  }

  /// The leaf type: `StrRule`, `NumRule<u8>`, `ListRule<StrRule>`.
  fn leaf(&self) -> TokenStream2 {
    match self {
      Kind::Str => quote!(::walrs_validation_poc::StrRule),
      Kind::Num(ty) => quote!(::walrs_validation_poc::NumRule<#ty>),
      Kind::List { kind, .. } => {
        let inner = kind.leaf();
        quote!(::walrs_validation_poc::CollectionRule<#inner>)
      }
      Kind::Custom(ty) => quote!(<#ty as ::walrs_validation_poc::Validatable>::Rule),
    }
  }

  /// The type the field's rules validate: `str`, `u8`, `[String]`.
  fn value(&self) -> TokenStream2 {
    match self {
      Kind::Str => quote!(str),
      Kind::Num(ty) => quote!(#ty),
      Kind::List { item, .. } => quote!([#item]),
      Kind::Custom(ty) => quote!(#ty),
    }
  }

  fn name(&self) -> &'static str {
    match self {
      Kind::Str => "string",
      Kind::Num(_) => "numeric",
      Kind::List { .. } => "collection",
      Kind::Custom(_) => "custom",
    }
  }

  /// Parses `rules(..)` or `each(..)` into a `Rules<leaf>` expression.
  fn tree(&self, meta: &ParseNestedMeta) -> Result<TokenStream2> {
    let mut rules = Vec::new();
    meta.parse_nested_meta(|rule| {
      rules.push(self.rule(&rule)?);
      Ok(())
    })?;
    match rules.len() {
      0 => Err(meta.error("expected at least one rule")),
      1 => Ok(rules.remove(0)),
      _ => Ok(quote!(::walrs_validation_poc::Rules::All(
        ::std::vec![#(#rules),*]
      ))),
    }
  }

  /// One rule, as a `Rules<leaf>` expression.
  fn rule(&self, meta: &ParseNestedMeta) -> Result<TokenStream2> {
    // The leaf type as an expression path: `NumRule::<u8>`.
    let leaf = match self {
      Kind::Str => quote!(::walrs_validation_poc::StrRule),
      Kind::Num(ty) => quote!(::walrs_validation_poc::NumRule::<#ty>),
      Kind::List { kind, .. } => {
        let inner = kind.leaf();
        quote!(::walrs_validation_poc::CollectionRule::<#inner>)
      }
      Kind::Custom(_) => {
        return Err(meta.error(
          "rules(..) only knows the rules of strings, numbers and Vec; \
           for this type use `rules = <expr>`",
        ));
      }
    };
    let name = meta
      .path
      .get_ident()
      .map(|ident| ident.unraw().to_string())
      .unwrap_or_default();
    let expr = |meta: &ParseNestedMeta| meta.value()?.parse::<Expr>();

    let rule = match (self, name.as_str()) {
      (Kind::Str, "not_blank") => quote!(#leaf::NotBlank),
      (Kind::Str, "email") => quote!(#leaf::Email(::core::default::Default::default())),
      (Kind::Str, "hostname") => quote!(#leaf::Hostname(::core::default::Default::default())),
      (Kind::Str, "min_length") => {
        let n = expr(meta)?;
        quote!(#leaf::MinLength(#n))
      }
      (Kind::Str, "max_length") => {
        let n = expr(meta)?;
        quote!(#leaf::MaxLength(#n))
      }
      (Kind::Str, "exact_length") => {
        let n = expr(meta)?;
        quote!(#leaf::ExactLength(#n))
      }
      (Kind::Str, "equals") => {
        let text = expr(meta)?;
        quote!(#leaf::Equals(::std::string::String::from(#text)))
      }
      (Kind::Str, "pattern") => {
        let source: LitStr = meta.value()?.parse()?;
        // The same crate compiles it at run time, so this cannot disagree.
        if let Err(err) = regex::Regex::new(&source.value()) {
          return Err(Error::new(source.span(), format!("invalid pattern: {err}")));
        }
        quote!(#leaf::pattern(#source).expect("pattern was checked by the derive"))
      }
      (Kind::Num(_), "min") => {
        let n = expr(meta)?;
        quote!(#leaf::Min(#n))
      }
      (Kind::Num(_), "max") => {
        let n = expr(meta)?;
        quote!(#leaf::Max(#n))
      }
      (Kind::Num(_), "equals") => {
        let n = expr(meta)?;
        quote!(#leaf::Equals(#n))
      }
      (Kind::Num(_), "step") => {
        let (mut base, mut step) = (None, None);
        meta.parse_nested_meta(|part| {
          if part.path.is_ident("base") {
            base = Some(expr(&part)?);
          } else if part.path.is_ident("step") {
            step = Some(expr(&part)?);
          } else {
            return Err(part.error("expected `base` or `step`"));
          }
          Ok(())
        })?;
        match (base, step) {
          (Some(base), Some(step)) => quote!(#leaf::Step { base: #base, step: #step }),
          _ => return Err(meta.error("expected `step(base = .., step = ..)`")),
        }
      }
      (Kind::List { .. }, "min_length") => {
        let n = expr(meta)?;
        quote!(#leaf::MinLength(#n))
      }
      (Kind::List { .. }, "max_length") => {
        let n = expr(meta)?;
        quote!(#leaf::MaxLength(#n))
      }
      (Kind::List { .. }, "exact_length") => {
        let n = expr(meta)?;
        quote!(#leaf::ExactLength(#n))
      }
      (Kind::List { kind, .. }, "each") => {
        let items = kind.tree(meta)?;
        quote!(#leaf::Each(#items))
      }
      _ => {
        let known = match self {
          Kind::Str => {
            "not_blank, min_length, max_length, exact_length, pattern, email, hostname, equals"
          }
          Kind::Num(_) => "min, max, equals, step",
          Kind::List { .. } => "min_length, max_length, exact_length, each",
          Kind::Custom(_) => unreachable!("rejected above"),
        };
        return Err(meta.error(format!(
          "unknown rule for a {} field; expected one of: {known}",
          self.name()
        )));
      }
    };
    Ok(quote!(::walrs_validation_poc::Rules::Rule(#rule)))
  }
}

fn last_ident(ty: &Type) -> Option<String> {
  match ty {
    Type::Path(path) if path.qself.is_none() => Some(path.path.segments.last()?.ident.to_string()),
    _ => None,
  }
}

/// `T` in `Wrapper<T>`.
fn generic_arg<'a>(ty: &'a Type, wrapper: &str) -> Option<&'a Type> {
  let Type::Path(path) = ty else { return None };
  let segment = path.path.segments.last()?;
  if segment.ident != wrapper {
    return None;
  }
  match &segment.arguments {
    PathArguments::AngleBracketed(args) => match args.args.first()? {
      GenericArgument::Type(inner) => Some(inner),
      _ => None,
    },
    _ => None,
  }
}

fn bool_value(meta: &ParseNestedMeta) -> Result<bool> {
  Ok(meta.value()?.parse::<LitBool>()?.value)
}

fn expand(input: DeriveInput) -> Result<TokenStream2> {
  let poc = quote!(::walrs_validation_poc);
  let Data::Struct(data) = &input.data else {
    return Err(Error::new(
      input.span(),
      "Fieldset can only be derived for a struct",
    ));
  };
  let Fields::Named(fields) = &data.fields else {
    return Err(Error::new(input.span(), "Fieldset needs named fields"));
  };

  let mut default_report_all: Option<bool> = None;
  let mut checks: Vec<Path> = Vec::new();
  for attr in input.attrs.iter().filter(|a| a.path().is_ident("fieldset")) {
    attr.parse_nested_meta(|meta| {
      if meta.path.is_ident("report_all") {
        default_report_all = Some(bool_value(&meta)?);
      } else if meta.path.is_ident("check") {
        checks.push(meta.value()?.parse()?);
      } else {
        return Err(meta.error("expected `report_all = ..` or `check = ..`"));
      }
      Ok(())
    })?;
  }

  let (mut accessors, mut filters, mut validations) = (Vec::new(), Vec::new(), Vec::new());
  for field in &fields.named {
    let Some(attr) = field.attrs.iter().find(|a| a.path().is_ident("field")) else {
      continue;
    };
    let ident = field.ident.as_ref().expect("named field");
    let name = ident.unraw().to_string();

    let optional_item = generic_arg(&field.ty, "Option");
    let ty = optional_item.unwrap_or(&field.ty);
    let kind = Kind::of(ty);

    let mut nested = false;
    let mut required = false;
    let mut report_all = default_report_all;
    let mut field_filters: Vec<TokenStream2> = Vec::new();
    let mut ruleset: Option<TokenStream2> = None;
    // A bare `#[field]` has no arguments to read.
    let arguments = |parse: &mut dyn FnMut(ParseNestedMeta) -> Result<()>| match &attr.meta {
      syn::Meta::Path(_) => Ok(()),
      _ => attr.parse_nested_meta(parse),
    };
    arguments(&mut |meta| {
      if meta.path.is_ident("nested") {
        nested = true;
      } else if meta.path.is_ident("required") {
        required = true;
      } else if meta.path.is_ident("report_all") {
        report_all = Some(bool_value(&meta)?);
      } else if meta.path.is_ident("filter") {
        meta.parse_nested_meta(|filter| {
          let variant = ["trim", "lowercase", "uppercase", "collapse_whitespace"]
            .iter()
            .zip(["Trim", "Lowercase", "Uppercase", "CollapseWhitespace"])
            .find(|(name, _)| filter.path.is_ident(name))
            .map(|(_, variant)| format_ident!("{variant}"))
            .ok_or_else(|| {
              filter.error("expected trim, lowercase, uppercase or collapse_whitespace")
            })?;
          field_filters.push(quote!(#poc::StrFilter::#variant));
          Ok(())
        })?;
      } else if meta.path.is_ident("rules") {
        if ruleset.is_some() {
          return Err(meta.error("`rules` given twice"));
        }
        // `rules = <expr>` takes any rule or tree; `rules(..)`
        // is the shorthand the derive checks.
        ruleset = Some(if meta.input.peek(syn::Token![=]) {
          let expr: Expr = meta.value()?.parse()?;
          quote!(#expr)
        } else {
          kind.tree(&meta)?
        });
      } else {
        return Err(meta.error(
          "expected nested, required, report_all = .., filter(..), rules(..) or rules = ..",
        ));
      }
      Ok(())
    })?;

    if nested {
      filters.push(quote!(this.#ident = #poc::Fieldset::filter(this.#ident);));
      validations.push(quote! {
        if let ::core::result::Result::Err(nested) = #poc::Fieldset::validate(&self.#ident) {
          out.nest(&#poc::Path::field(#name), nested);
        }
      });
      continue;
    }

    let kind = &kind;
    if !field_filters.is_empty() {
      let apply = quote!(|value| #poc::StrFilter::apply_all(&[#(#field_filters),*], value));
      let is_strings = matches!(kind, Kind::List { kind, .. } if matches!(**kind, Kind::Str));
      filters.push(match (kind, optional_item.is_some()) {
        (Kind::Str, false) => quote!(this.#ident = (#apply)(this.#ident);),
        (Kind::Str, true) => quote!(this.#ident = this.#ident.map(#apply);),
        (_, false) if is_strings => {
          quote!(this.#ident = this.#ident.into_iter().map(#apply).collect();)
        }
        _ => {
          return Err(Error::new(
            field.ty.span(),
            "filter(..) needs a String, Option<String> or Vec<String> field",
          ));
        }
      });
    }

    let (value, leaf) = (kind.value(), kind.leaf());
    let field_ty = quote!(#poc::Field<#value, #leaf>);
    let accessor = format_ident!("{}_field", ident.unraw());
    let presence = (optional_item.is_some() && !required).then(|| quote!(.optional()));
    let report_all = (report_all == Some(true)).then(|| quote!(let rules = rules.report_all();));
    let rules = ruleset.map(|ruleset| {
      quote! {
        let rules: #poc::Rules<#leaf> = ::core::convert::Into::into(#ruleset);
        #report_all
        let field = field.rules(rules);
      }
    });
    let doc = format!("The `{name}` field: its presence and rules, built once.");
    accessors.push(quote! {
      #[doc = #doc]
      pub fn #accessor() -> &'static #field_ty {
        static FIELD: ::std::sync::LazyLock<#field_ty> = ::std::sync::LazyLock::new(|| {
          let field = #poc::Field::new(#name) #presence;
          #rules
          field
        });
        &FIELD
      }
    });

    let result = match (optional_item.is_some(), kind) {
      (false, _) => quote!(field.validate(&self.#ident)),
      (true, Kind::Num(_) | Kind::Custom(_)) => {
        quote!(field.validate_option(self.#ident.as_ref()))
      }
      (true, _) => quote!(field.validate_option(self.#ident.as_deref())),
    };
    validations.push(quote! {
      let field = Self::#accessor();
      out.record(#poc::Path::field(field.name), #result);
    });
  }

  let ident = &input.ident;
  let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
  Ok(quote! {
    impl #impl_generics #ident #ty_generics #where_clause {
      #(#accessors)*
    }

    impl #impl_generics #poc::Fieldset for #ident #ty_generics #where_clause {
      fn filter(self) -> Self {
        #[allow(unused_mut)]
        let mut this = self;
        #(#filters)*
        this
      }

      fn validate(&self) -> ::core::result::Result<(), #poc::FieldViolations> {
        let mut out = #poc::FieldViolations::new();
        #(#validations)*
        #(
          if let ::core::result::Result::Err(violation) = #checks(self) {
            out.push(#poc::Path::root(), violation);
          }
        )*
        out.into_result()
      }
    }
  })
}
