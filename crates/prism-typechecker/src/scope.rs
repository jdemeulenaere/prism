//! Lexical scoping and symbol environments for semantic analysis.

use crate::error::TypeError;
use crate::types::{NominalId, Type};
use prism_ast::{Span, Visibility};
use prism_typed_tree::LocalId;
use prism_typed_tree::TypeParameter;
use std::collections::HashMap;

/// Declared mutability of a binding (`val` vs `var`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mutability {
    Val,
    Var,
}

/// The semantic classification of an identifier in the symbol table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SymbolKind {
    /// Local variable, constant, or function parameter binding, or a top-level `val`.
    Variable {
        ty: Type,
        mutability: Mutability,
        visibility: Visibility,
        defining_package: Option<String>,
        /// The binding of the body being checked, for a local; `None` for a top-level `val`.
        local: Option<LocalId>,
        /// The defining module, for a top-level `val` or a payload-free variant.
        module: Option<String>,
    },
    /// Function declaration, or a payload variant's constructor. The function type mentions the
    /// declaration's own `type_parameters`, if it is generic.
    Function {
        fn_type: Type,
        type_parameters: Vec<TypeParameter>,
        param_names: Vec<String>,
        defaults: Vec<Option<prism_ast::DefaultInputs>>,
        visibility: Visibility,
        defining_package: Option<String>,
        /// The defining module.
        module: String,
        /// The type of the context parameter (`context(scope: RowScope)`), which a call passes
        /// from its context (D6 of `receiver-lambdas`).
        context: Option<Type>,
        /// The index of the `vararg` parameter, whose type in `fn_type` is a `List<E>` a call
        /// packs its elements into (D7 of `vararg`); a property of the declaration, like
        /// `param_names` and `defaults`.
        vararg: Option<usize>,
    },
    /// Struct declaration. Its fields live in the checker's type table under `id`.
    Struct {
        id: NominalId,
        visibility: Visibility,
        defining_package: Option<String>,
    },
    /// Enum declaration. Its variants live in the checker's type table under `id`.
    Enum {
        id: NominalId,
        visibility: Visibility,
        defining_package: Option<String>,
    },
}

/// A resolved symbol with its type, definition span, and mutability/visibility attributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub span: Span,
}

impl Symbol {
    pub fn variable(name: impl Into<String>, ty: Type, mutability: Mutability, span: Span) -> Self {
        Self {
            name: name.into(),
            kind: SymbolKind::Variable {
                ty,
                mutability,
                visibility: Visibility::Private,
                defining_package: None,
                local: None,
                module: None,
            },
            span,
        }
    }

    pub fn top_level_variable(
        name: impl Into<String>,
        ty: Type,
        mutability: Mutability,
        visibility: Visibility,
        defining_package: Option<String>,
        span: Span,
    ) -> Self {
        Self {
            name: name.into(),
            kind: SymbolKind::Variable {
                ty,
                mutability,
                visibility,
                defining_package,
                local: None,
                module: None,
            },
            span,
        }
    }

    pub fn function(
        name: impl Into<String>,
        fn_type: Type,
        visibility: Visibility,
        defining_package: Option<String>,
        span: Span,
    ) -> Self {
        Self {
            name: name.into(),
            kind: SymbolKind::Function {
                fn_type,
                type_parameters: Vec::new(),
                param_names: Vec::new(),
                defaults: Vec::new(),
                visibility,
                defining_package,
                module: String::new(),
                context: None,
                vararg: None,
            },
            span,
        }
    }

    pub fn function_with_defaults(
        name: impl Into<String>,
        fn_type: Type,
        param_names: Vec<String>,
        defaults: Vec<Option<prism_ast::DefaultInputs>>,
        visibility: Visibility,
        defining_package: Option<String>,
        span: Span,
    ) -> Self {
        Self {
            name: name.into(),
            kind: SymbolKind::Function {
                fn_type,
                type_parameters: Vec::new(),
                param_names,
                defaults,
                visibility,
                defining_package,
                module: String::new(),
                context: None,
                vararg: None,
            },
            span,
        }
    }

    pub fn struct_decl(
        id: NominalId,
        visibility: Visibility,
        defining_package: Option<String>,
        span: Span,
    ) -> Self {
        Self {
            name: id.name.clone(),
            kind: SymbolKind::Struct {
                id,
                visibility,
                defining_package,
            },
            span,
        }
    }

    pub fn enum_decl(
        id: NominalId,
        visibility: Visibility,
        defining_package: Option<String>,
        span: Span,
    ) -> Self {
        Self {
            name: id.name.clone(),
            kind: SymbolKind::Enum {
                id,
                visibility,
                defining_package,
            },
            span,
        }
    }

    /// The symbol, bound to the binding `local` of the body being checked.
    pub fn with_local(mut self, id: LocalId) -> Self {
        if let SymbolKind::Variable { local, .. } = &mut self.kind {
            *local = Some(id);
        }
        self
    }

    /// The symbol of a function with the context parameter type `context`.
    pub fn with_context(mut self, context: Option<Type>) -> Self {
        if let SymbolKind::Function { context: own, .. } = &mut self.kind {
            *own = context;
        }
        self
    }

    /// The symbol of a function whose parameter `vararg` is a vararg.
    pub fn with_vararg(mut self, index: Option<usize>) -> Self {
        if let SymbolKind::Function { vararg, .. } = &mut self.kind {
            *vararg = index;
        }
        self
    }

    /// The index of a function symbol's vararg parameter, if it has one.
    pub fn vararg(&self) -> Option<usize> {
        match &self.kind {
            SymbolKind::Function { vararg, .. } => *vararg,
            _ => None,
        }
    }

    /// The context parameter type of a function symbol, if it has one.
    pub fn context(&self) -> Option<&Type> {
        match &self.kind {
            SymbolKind::Function { context, .. } => context.as_ref(),
            _ => None,
        }
    }

    /// The symbol of a generic function or variant constructor with `parameters`.
    pub fn with_type_parameters(mut self, parameters: Vec<TypeParameter>) -> Self {
        if let SymbolKind::Function {
            type_parameters, ..
        } = &mut self.kind
        {
            *type_parameters = parameters;
        }
        self
    }

    /// The type parameters of a generic function or variant constructor, empty otherwise.
    pub fn type_parameters(&self) -> &[TypeParameter] {
        match &self.kind {
            SymbolKind::Function {
                type_parameters, ..
            } => type_parameters,
            _ => &[],
        }
    }

    /// The symbol, declared by module `defining_module`. Only top-level values and functions
    /// record their module.
    pub fn with_module(mut self, defining_module: impl Into<String>) -> Self {
        match &mut self.kind {
            SymbolKind::Variable { module, .. } => *module = Some(defining_module.into()),
            SymbolKind::Function { module, .. } => *module = defining_module.into(),
            SymbolKind::Struct { .. } | SymbolKind::Enum { .. } => {}
        }
        self
    }

    pub fn visibility(&self) -> Visibility {
        match &self.kind {
            SymbolKind::Variable { visibility, .. } => *visibility,
            SymbolKind::Function { visibility, .. } => *visibility,
            SymbolKind::Struct { visibility, .. } => *visibility,
            SymbolKind::Enum { visibility, .. } => *visibility,
        }
    }

    pub fn defining_package(&self) -> Option<&str> {
        match &self.kind {
            SymbolKind::Variable {
                defining_package, ..
            } => defining_package.as_deref(),
            SymbolKind::Function {
                defining_package, ..
            } => defining_package.as_deref(),
            SymbolKind::Struct {
                defining_package, ..
            } => defining_package.as_deref(),
            SymbolKind::Enum {
                defining_package, ..
            } => defining_package.as_deref(),
        }
    }

    pub fn ty(&self) -> Type {
        match &self.kind {
            SymbolKind::Variable { ty, .. } => ty.clone(),
            SymbolKind::Function { fn_type, .. } => fn_type.clone(),
            SymbolKind::Struct { id, .. } => Type::plain_struct(id.clone()),
            SymbolKind::Enum { id, .. } => Type::plain_enum(id.clone()),
        }
    }
}

/// Lexical scope environment tracking nested block scopes and shadowing.
///
/// A scoped symbol table: each name maps to its bindings, innermost last, each with the level
/// that declares it, so looking a name up hashes it once however deeply the use is nested
/// (closures nested through their calls' trailing lambdas nest scopes as deep as the source).
/// Each level lists the names it declares, which leaving it unbinds.
#[derive(Debug, Clone)]
pub struct ScopeStack {
    /// Each name's bindings, ordered by level, innermost last. Level 0 is the module scope.
    bindings: HashMap<String, Vec<(usize, Symbol)>>,
    /// The names each open level declares, the module scope first.
    levels: Vec<Vec<String>>,
    /// The innermost level [`Self::take_locals`] hides, `0` when none is hidden: a binding is
    /// visible when it is the module scope's or declared deeper than this.
    hidden_through: usize,
    /// The symbols the file's scope brings, by level (D3 of `packages-and-imports`): its
    /// package imports of one name, its package's other files, its star imports and its
    /// root-anchored and sibling imports, and the default imports. Each name maps to one
    /// candidate per declaring module; the first level with a candidate of the kind wanted
    /// decides, and a name with several candidates there is ambiguous at use. The package
    /// imports come before the module scope, the other levels after it.
    imports: [HashMap<String, Vec<(String, Symbol)>>; IMPORT_LEVELS],
}

/// The number of levels of a file's scope.
pub const IMPORT_LEVELS: usize = 4;

/// The level of the names a file's scope brings (D3 of `packages-and-imports`), in the order
/// names resolve through them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ImportLevel {
    /// A package import of the name (`import a.b.C`, `import a.b.C as D`), which comes before
    /// the file's own declarations.
    Explicit = 0,
    /// The other files of the file's package.
    Package = 1,
    /// A star import (`import a.b.*`), or a root-anchored or sibling import.
    Star = 2,
    /// A default import.
    Default = 3,
}

impl ImportLevel {
    /// The level numbered `level`, from 1 for a package import to 4 for a default import, as
    /// the resolver numbers them.
    pub fn numbered(level: u8) -> Self {
        match level {
            1 => ImportLevel::Explicit,
            2 => ImportLevel::Package,
            3 => ImportLevel::Star,
            _ => ImportLevel::Default,
        }
    }
}

/// The nested levels [`ScopeStack::take_locals`] hid, which [`ScopeStack::restore_locals`]
/// shows again.
#[derive(Debug)]
pub struct DetachedLocals {
    /// The levels open when they were hidden.
    depth: usize,
    /// The innermost level hidden before.
    hidden_through: usize,
}

/// The result of looking a name up among the imports.
pub enum ImportLookup<'a> {
    /// No import exports the name.
    None,
    /// Exactly one import exports the name.
    One(&'a Symbol),
    /// Several imports export the name; holds their module paths.
    Ambiguous(Vec<String>),
}

impl ScopeStack {
    /// Initializes an environment with a global/module-level scope.
    pub fn new() -> Self {
        Self {
            bindings: HashMap::new(),
            levels: vec![Vec::new()],
            hidden_through: 0,
            imports: Default::default(),
        }
    }

    /// Adds a symbol exported by the module `module` at the level of star and path imports
    /// ([`Self::define_import_at`]).
    pub fn define_import(&mut self, module: &str, symbol: Symbol) {
        let name = symbol.name.clone();
        self.define_import_at(ImportLevel::Star, module, &name, symbol);
    }

    /// Adds a symbol declared by the module `module` to the level `level` of the file's scope,
    /// under the name `visible`: the symbol's own, or the alias of an import
    /// (`import a.b.C as D`), the symbol keeping the name it is declared under. A module
    /// contributes at most one candidate per name and level, except a struct and its companion
    /// value (D4 of `ui-toolkit`), which it contributes both.
    pub fn define_import_at(
        &mut self,
        level: ImportLevel,
        module: &str,
        visible: &str,
        symbol: Symbol,
    ) {
        let candidates = self.imports[level as usize]
            .entry(visible.to_string())
            .or_default();
        let companion = |other: &Symbol| {
            matches!(
                (&other.kind, &symbol.kind),
                (SymbolKind::Struct { .. }, SymbolKind::Variable { .. })
                    | (SymbolKind::Variable { .. }, SymbolKind::Struct { .. })
            )
        };
        if !candidates
            .iter()
            .any(|(m, other)| m == module && !companion(other))
        {
            candidates.push((module.to_string(), symbol));
        }
    }

    /// Looks `name` up among the levels of the file's scope, keeping only candidates accepted
    /// by `keep`: the first level with one decides. A module that gives a struct and its
    /// companion value under the name counts once, as its value: the struct is what
    /// [`Self::lookup_type`] and [`Self::lookup_constructor`] find.
    pub fn lookup_import(&self, name: &str, keep: impl Fn(&Symbol) -> bool) -> ImportLookup<'_> {
        self.lookup_levels(0..IMPORT_LEVELS, name, keep)
    }

    /// [`Self::lookup_import`] among the levels `levels` only.
    fn lookup_levels(
        &self,
        levels: std::ops::Range<usize>,
        name: &str,
        keep: impl Fn(&Symbol) -> bool,
    ) -> ImportLookup<'_> {
        for level in &self.imports[levels] {
            let Some(declared) = level.get(name) else {
                continue;
            };
            let mut candidates: Vec<&(String, Symbol)> =
                declared.iter().filter(|(_, sym)| keep(sym)).collect();
            if candidates.len() == 2 && candidates[0].0 == candidates[1].0 {
                candidates.retain(|(_, symbol)| !is_type_symbol(symbol));
            }
            match candidates.as_slice() {
                [] => continue,
                [(_, sym)] => return ImportLookup::One(sym),
                many => {
                    return ImportLookup::Ambiguous(many.iter().map(|(m, _)| m.clone()).collect())
                }
            }
        }
        ImportLookup::None
    }

    /// The levels after the module scope: the package, star and default levels.
    const AFTER_MODULE: std::ops::Range<usize> = 1..IMPORT_LEVELS;
    /// The level before the module scope: the file's package imports of one name.
    const BEFORE_MODULE: std::ops::Range<usize> = 0..1;

    /// Whether a package import of the file gives `name`, which then means that import
    /// wherever no local declares it, the file's own declaration of the name included.
    fn is_explicitly_imported(&self, name: &str) -> bool {
        self.imports[ImportLevel::Explicit as usize].contains_key(name)
    }

    /// The innermost visible binding of `name` that is a local: declared in a scope nested
    /// inside the module scope.
    fn local(&self, name: &str) -> Option<&Symbol> {
        self.visible(name)
            .next()
            .filter(|(level, _)| *level > 0)
            .map(|(_, symbol)| symbol)
    }

    /// Pushes a new nested lexical scope level (e.g. entering a block or function body).
    pub fn enter_scope(&mut self) {
        self.levels.push(Vec::new());
    }

    /// Pops the innermost lexical scope level, unbinding the names it declares. The module
    /// scope and the levels [`Self::take_locals`] hides are never popped.
    pub fn exit_scope(&mut self) {
        let level = self.current_level();
        if level == 0 || level <= self.hidden_through {
            return;
        }
        for name in self.levels.pop().expect("a nested level") {
            if let Some(bindings) = self.bindings.get_mut(&name) {
                // A name `remove` already unbound, or declared twice after a removal, may
                // have no binding of this level left.
                if bindings.last().is_some_and(|(at, _)| *at == level) {
                    bindings.pop();
                }
            }
        }
    }

    /// Number of active scope levels (1 = module level).
    pub fn depth(&self) -> usize {
        self.levels.len()
    }

    /// The level of the innermost scope.
    fn current_level(&self) -> usize {
        self.levels.len() - 1
    }

    /// Whether a binding declared at `level` is visible.
    fn is_visible(&self, level: usize) -> bool {
        level == 0 || level > self.hidden_through
    }

    /// The visible bindings of `name`, innermost first, with their levels.
    fn visible(&self, name: &str) -> impl Iterator<Item = &(usize, Symbol)> {
        self.bindings
            .get(name)
            .into_iter()
            .flat_map(|bindings| bindings.iter().rev())
            .filter(|(level, _)| self.is_visible(*level))
    }

    /// The visible bindings of `name` that an inner binding of it shadows, innermost first: the
    /// receivers of enclosing extensions and lambdas, for `this` (D4 of `receiver-lambdas`).
    pub fn shadowed(&self, name: &str) -> impl Iterator<Item = &Symbol> {
        self.visible(name).skip(1).map(|(_, symbol)| symbol)
    }

    /// Defines a symbol in the current (innermost) scope level.
    ///
    /// Rejects duplicate definitions within the same scope with `E4010`.
    /// Shadowing a declaration from an enclosing outer scope is permitted.
    #[allow(clippy::result_large_err)]
    pub fn define(&mut self, symbol: Symbol) -> Result<(), TypeError> {
        let level = self.current_level();
        let bindings = self.bindings.entry(symbol.name.clone()).or_default();
        if bindings.last().is_some_and(|(at, _)| *at == level) {
            return Err(TypeError::DuplicateSymbol {
                name: symbol.name,
                span: symbol.span,
            });
        }
        self.levels[level].push(symbol.name.clone());
        bindings.push((level, symbol));
        Ok(())
    }

    /// Defines the top-level value `symbol` as the companion value of the struct of its name
    /// that the module scope already declares (D4 of `ui-toolkit`): the name then means the
    /// value in value positions, the struct in type positions, and its constructor as a callee.
    /// Without such a struct it is [`Self::define`], so every other pair is still `E4010`.
    #[allow(clippy::result_large_err)]
    pub fn define_companion(&mut self, symbol: Symbol) -> Result<(), TypeError> {
        let has_struct = self.current_level() == 0
            && self.bindings.get(&symbol.name).is_some_and(|bindings| {
                matches!(
                    bindings.as_slice(),
                    [(
                        0,
                        Symbol {
                            kind: SymbolKind::Struct { .. },
                            ..
                        }
                    )]
                )
            });
        if !has_struct {
            return self.define(symbol);
        }
        self.levels[0].push(symbol.name.clone());
        self.bindings
            .get_mut(&symbol.name)
            .expect("the struct's binding")
            .push((0, symbol));
        Ok(())
    }

    /// The struct a call `name(...)` constructs: the innermost binding of `name` when it is a
    /// struct, the struct of a companion value the name otherwise resolves to (D4 of
    /// `ui-toolkit`), or `None`. A package import of the name comes before the module scope,
    /// the other levels of the file's scope after it.
    pub fn lookup_constructor(&self, name: &str) -> Option<&Symbol> {
        if self.local(name).is_some() {
            return None;
        }
        if self.is_explicitly_imported(name) {
            return self.imported_constructor(Self::BEFORE_MODULE, name);
        }
        let mut visible = self.visible(name);
        if let Some((level, symbol)) = visible.next() {
            return match &symbol.kind {
                SymbolKind::Struct { .. } => Some(symbol),
                SymbolKind::Variable { local: None, .. } if *level == 0 => visible
                    .next()
                    .filter(|(level, other)| {
                        *level == 0 && matches!(other.kind, SymbolKind::Struct { .. })
                    })
                    .map(|(_, other)| other),
                _ => None,
            };
        }
        self.imported_constructor(Self::AFTER_MODULE, name)
    }

    /// The struct the first of `levels` that gives `name` constructs by it: the one candidate
    /// when it is a struct, or the struct of one module's struct and companion value.
    fn imported_constructor(&self, levels: std::ops::Range<usize>, name: &str) -> Option<&Symbol> {
        let candidates = self.imports[levels]
            .iter()
            .find_map(|level| level.get(name))?;
        match candidates.as_slice() {
            [(_, symbol)] => matches!(symbol.kind, SymbolKind::Struct { .. }).then_some(symbol),
            [(first, a), (second, b)] if first == second => [a, b]
                .into_iter()
                .find(|symbol| matches!(symbol.kind, SymbolKind::Struct { .. })),
            _ => None,
        }
    }

    /// Looks up an identifier starting from the innermost scope outwards without emitting an error.
    ///
    /// A name no local declares is looked up among the file's package imports, then in the
    /// module scope, then in the other levels of the file's scope; an ambiguous level gives
    /// `None` (use [`Self::resolve`] to report it).
    pub fn lookup(&self, name: &str) -> Option<&Symbol> {
        if let Some(symbol) = self.local(name) {
            return Some(symbol);
        }
        let levels = if self.is_explicitly_imported(name) {
            Self::BEFORE_MODULE
        } else if let Some((_, symbol)) = self.visible(name).next() {
            return Some(symbol);
        } else {
            Self::AFTER_MODULE
        };
        match self.lookup_levels(levels, name, |_| true) {
            ImportLookup::One(symbol) => Some(symbol),
            ImportLookup::None | ImportLookup::Ambiguous(_) => None,
        }
    }

    /// Looks up a nominal type name (struct or enum declaration): a package import of the name
    /// that is a type, then the scopes from the innermost outwards, skipping value symbols
    /// (variables, functions) that share the name, then the other levels of the file's scope.
    /// An ambiguous level gives `None` (see [`Self::lookup_import`]).
    pub fn lookup_type(&self, name: &str) -> Option<&Symbol> {
        if self.is_explicitly_imported(name) {
            match self.lookup_levels(Self::BEFORE_MODULE, name, is_type_symbol) {
                ImportLookup::One(symbol) => return Some(symbol),
                ImportLookup::Ambiguous(_) => return None,
                ImportLookup::None => {}
            }
        }
        let in_scope = self
            .visible(name)
            .map(|(_, symbol)| symbol)
            .find(|symbol| is_type_symbol(symbol));
        match in_scope {
            Some(symbol) => Some(symbol),
            None => match self.lookup_levels(Self::AFTER_MODULE, name, is_type_symbol) {
                ImportLookup::One(symbol) => Some(symbol),
                ImportLookup::None | ImportLookup::Ambiguous(_) => None,
            },
        }
    }

    /// The modules that give the type name `name` at the level that decides it, when several
    /// do (`E4012`): a package import of the name, else, when no scope declares a type of the
    /// name, the first other level with one.
    pub fn ambiguous_type(&self, name: &str) -> Option<Vec<String>> {
        if let ImportLookup::Ambiguous(modules) =
            self.lookup_levels(Self::BEFORE_MODULE, name, is_type_symbol)
        {
            return Some(modules);
        }
        if self.lookup_type(name).is_some() {
            return None;
        }
        match self.lookup_levels(Self::AFTER_MODULE, name, is_type_symbol) {
            ImportLookup::Ambiguous(modules) => Some(modules),
            _ => None,
        }
    }

    /// Resolves an identifier: a local, then the file's package imports of the name, then the
    /// module scope, then the other levels of the file's scope.
    ///
    /// Returns `Err(TypeError::UnresolvedSymbol)` (`E4001`) if nothing declares it, and
    /// `Err(TypeError::AmbiguousImport)` (`E4012`) if the level that decides it has several
    /// candidates.
    #[allow(clippy::result_large_err)]
    pub fn resolve(&self, name: &str, span: Span) -> Result<&Symbol, TypeError> {
        if let Some(symbol) = self.local(name) {
            return Ok(symbol);
        }
        let levels = if self.is_explicitly_imported(name) {
            Self::BEFORE_MODULE
        } else if let Some((_, symbol)) = self.visible(name).next() {
            return Ok(symbol);
        } else {
            Self::AFTER_MODULE
        };
        match self.lookup_levels(levels, name, |_| true) {
            ImportLookup::One(symbol) => Ok(symbol),
            ImportLookup::Ambiguous(modules) => Err(TypeError::AmbiguousImport {
                name: name.to_string(),
                modules,
                span,
            }),
            ImportLookup::None => Err(TypeError::UnresolvedSymbol {
                name: name.to_string(),
                span,
                import_suggestions: Vec::new(),
            }),
        }
    }

    /// Hides every scope level nested inside the module scope, so only the module scope's names
    /// resolve and the levels entered next start fresh. [`Self::restore_locals`] shows them
    /// again. Used to check a declaration's body on demand while another body is being checked.
    /// It costs nothing per hidden binding.
    pub fn take_locals(&mut self) -> DetachedLocals {
        let detached = DetachedLocals {
            depth: self.levels.len(),
            hidden_through: self.hidden_through,
        };
        self.hidden_through = self.current_level();
        detached
    }

    /// Shows the levels hidden by [`Self::take_locals`] again, leaving any level entered since.
    pub fn restore_locals(&mut self, detached: DetachedLocals) {
        while self.levels.len() > detached.depth {
            self.exit_scope();
        }
        self.hidden_through = detached.hidden_through;
    }

    /// Removes a symbol from the current (innermost) scope level, returning it if it was there.
    pub fn remove(&mut self, name: &str) -> Option<Symbol> {
        let level = self.current_level();
        let bindings = self.bindings.get_mut(name)?;
        if bindings.last().is_some_and(|(at, _)| *at == level) {
            // The level's list keeps the name; leaving the level skips it (`exit_scope`).
            bindings.pop().map(|(_, symbol)| symbol)
        } else {
            None
        }
    }

    /// Whether `name` currently resolves to a module-level symbol (it is declared at module
    /// level and no nested scope shadows it).
    pub fn resolves_at_module_level(&self, name: &str) -> bool {
        matches!(self.visible(name).next(), Some((0, _))) && !self.is_explicitly_imported(name)
    }

    /// Whether `name` currently resolves to a local: a symbol of a scope nested inside the module
    /// scope (a parameter, a local binding, a loop variable).
    pub fn resolves_to_local(&self, name: &str) -> bool {
        matches!(self.visible(name).next(), Some((level, _)) if *level > 0)
    }

    /// Updates the type of an existing symbol in the innermost scope that defines it
    /// (useful for inferred private expression bodies).
    pub fn update_type(&mut self, name: &str, new_type: Type) -> bool {
        let hidden_through = self.hidden_through;
        let Some(bindings) = self.bindings.get_mut(name) else {
            return false;
        };
        let visible = bindings
            .iter_mut()
            .rev()
            .find(|(level, _)| *level == 0 || *level > hidden_through);
        let Some((_, symbol)) = visible else {
            return false;
        };
        match &mut symbol.kind {
            SymbolKind::Variable { ty, .. } => *ty = new_type,
            SymbolKind::Function { fn_type, .. } => *fn_type = new_type,
            _ => {}
        }
        true
    }
}

/// Whether `symbol` declares a nominal type (a struct or an enum).
pub fn is_type_symbol(symbol: &Symbol) -> bool {
    matches!(
        symbol.kind,
        SymbolKind::Struct { .. } | SymbolKind::Enum { .. }
    )
}

impl Default for ScopeStack {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_define_and_resolve_local_symbol() {
        let mut env = ScopeStack::new();
        let sym = Symbol::variable("x", Type::Int, Mutability::Val, Span::dummy());
        env.define(sym.clone()).unwrap();

        let resolved = env.resolve("x", Span::dummy()).unwrap();
        assert_eq!(resolved.name, "x");
        assert_eq!(resolved.ty(), Type::Int);
    }

    #[test]
    fn test_duplicate_symbol_in_same_scope_rejected_e4010() {
        let mut env = ScopeStack::new();
        let sym1 = Symbol::variable("x", Type::Int, Mutability::Val, Span::dummy());
        let sym2 = Symbol::variable("x", Type::String, Mutability::Var, Span::dummy());

        env.define(sym1).unwrap();
        let err = env.define(sym2).unwrap_err();
        assert_eq!(err.code(), "E4010");
    }

    #[test]
    fn test_shadowing_across_nested_scopes_allowed() {
        let mut env = ScopeStack::new();
        let sym_outer = Symbol::variable("x", Type::Int, Mutability::Val, Span::dummy());
        env.define(sym_outer).unwrap();

        env.enter_scope();
        let sym_inner = Symbol::variable("x", Type::String, Mutability::Var, Span::dummy());
        env.define(sym_inner).unwrap();

        // Resolves to innermost
        let resolved = env.resolve("x", Span::dummy()).unwrap();
        assert_eq!(resolved.ty(), Type::String);

        env.exit_scope();
        // Resolves to outer
        let resolved_outer = env.resolve("x", Span::dummy()).unwrap();
        assert_eq!(resolved_outer.ty(), Type::Int);
    }

    #[test]
    fn test_lookup_type_skips_shadowing_value_symbols() {
        let mut env = ScopeStack::new();
        let user = Symbol::struct_decl(
            NominalId::new("<test>", "User"),
            Visibility::Private,
            None,
            Span::dummy(),
        );
        env.define(user).unwrap();

        env.enter_scope();
        env.define(Symbol::variable(
            "User",
            Type::Int,
            Mutability::Val,
            Span::dummy(),
        ))
        .unwrap();

        // Value lookup finds the shadowing variable; type lookup still finds the struct.
        assert_eq!(env.lookup("User").unwrap().ty(), Type::Int);
        let ty_sym = env.lookup_type("User").unwrap();
        assert!(matches!(ty_sym.kind, SymbolKind::Struct { .. }));
        assert!(env.lookup_type("Missing").is_none());
    }

    #[test]
    fn test_taken_locals_are_hidden_until_restored() {
        let mut env = ScopeStack::new();
        env.define(Symbol::variable(
            "x",
            Type::Int,
            Mutability::Val,
            Span::dummy(),
        ))
        .unwrap();
        env.enter_scope();
        env.define(Symbol::variable(
            "x",
            Type::String,
            Mutability::Val,
            Span::dummy(),
        ))
        .unwrap();
        env.define(Symbol::variable(
            "y",
            Type::Int,
            Mutability::Val,
            Span::dummy(),
        ))
        .unwrap();

        let detached = env.take_locals();
        // Only the module scope resolves, and a fresh level may declare the hidden names.
        assert_eq!(env.lookup("x").unwrap().ty(), Type::Int);
        assert!(env.lookup("y").is_none());
        assert!(env.resolves_at_module_level("x"));
        env.enter_scope();
        env.define(Symbol::variable(
            "y",
            Type::String,
            Mutability::Val,
            Span::dummy(),
        ))
        .unwrap();
        assert!(env.resolves_to_local("y"));
        env.exit_scope();
        // Leaving more levels than were entered never pops a hidden one.
        env.exit_scope();
        env.restore_locals(detached);

        assert_eq!(env.lookup("x").unwrap().ty(), Type::String);
        assert_eq!(env.lookup("y").unwrap().ty(), Type::Int);
        env.exit_scope();
        assert_eq!(env.lookup("x").unwrap().ty(), Type::Int);
        assert!(env.lookup("y").is_none());
    }

    fn struct_symbol(name: &str) -> Symbol {
        Symbol::struct_decl(
            NominalId::new("<test>", name),
            Visibility::Public,
            None,
            Span::dummy(),
        )
    }

    fn top_level_value(name: &str, ty: Type) -> Symbol {
        Symbol::top_level_variable(
            name,
            ty,
            Mutability::Val,
            Visibility::Public,
            None,
            Span::dummy(),
        )
        .with_module("<test>")
    }

    /// `ui-toolkit` D4: a struct and a top-level value of one file may share a name.
    #[test]
    fn a_struct_and_its_companion_value_share_a_name() {
        let mut env = ScopeStack::new();
        env.define(struct_symbol("Color")).unwrap();
        env.define_companion(top_level_value("Color", Type::Int))
            .unwrap();
        assert_eq!(env.lookup("Color").unwrap().ty(), Type::Int, "the value");
        assert!(matches!(
            env.lookup_type("Color").unwrap().kind,
            SymbolKind::Struct { .. }
        ));
        assert!(matches!(
            env.lookup_constructor("Color").unwrap().kind,
            SymbolKind::Struct { .. }
        ));
        // A third binding, or a second value, is still a duplicate.
        let err = env
            .define_companion(top_level_value("Color", Type::Int))
            .unwrap_err();
        assert_eq!(err.code(), "E4010");
        // A value without a struct is defined as any value, and constructs nothing.
        env.define_companion(top_level_value("Plain", Type::Int))
            .unwrap();
        assert!(env.lookup_constructor("Plain").is_none());
        // A local shadows the pair: the call names the local.
        env.enter_scope();
        env.define(Symbol::variable(
            "Color",
            Type::Bool,
            Mutability::Val,
            Span::dummy(),
        ))
        .unwrap();
        assert!(env.lookup_constructor("Color").is_none());
        assert_eq!(env.lookup("Color").unwrap().ty(), Type::Bool);
    }

    #[test]
    fn an_enum_or_a_second_struct_is_no_companion() {
        let mut env = ScopeStack::new();
        env.define(Symbol::enum_decl(
            NominalId::new("<test>", "Mode"),
            Visibility::Public,
            None,
            Span::dummy(),
        ))
        .unwrap();
        let err = env
            .define_companion(top_level_value("Mode", Type::Int))
            .unwrap_err();
        assert_eq!(err.code(), "E4010");
        env.define(struct_symbol("User")).unwrap();
        assert_eq!(
            env.define(struct_symbol("User")).unwrap_err().code(),
            "E4010"
        );
    }

    #[test]
    fn an_import_brings_a_struct_and_its_companion_value() {
        let mut env = ScopeStack::new();
        env.define_import("lib/shape", struct_symbol("Size"));
        env.define_import("lib/shape", top_level_value("Size", Type::Int));
        // A second struct of the module is still dropped.
        env.define_import("lib/shape", struct_symbol("Size"));
        assert_eq!(env.lookup("Size").unwrap().ty(), Type::Int);
        assert_eq!(env.resolve("Size", Span::dummy()).unwrap().ty(), Type::Int);
        assert!(matches!(
            env.lookup_type("Size").unwrap().kind,
            SymbolKind::Struct { .. }
        ));
        assert!(matches!(
            env.lookup_constructor("Size").unwrap().kind,
            SymbolKind::Struct { .. }
        ));
        // Another module exporting the name makes it ambiguous.
        env.define_import("lib/other", top_level_value("Size", Type::Int));
        assert!(env.lookup("Size").is_none());
        assert!(env.lookup_constructor("Size").is_none());
    }

    fn function(name: &str, module: &str) -> Symbol {
        Symbol::function(
            name,
            Type::function(false, Vec::new(), Type::Int),
            Visibility::Public,
            None,
            Span::dummy(),
        )
        .with_module(module)
    }

    fn module_of(symbol: &Symbol) -> &str {
        match &symbol.kind {
            SymbolKind::Function { module, .. } => module,
            SymbolKind::Variable { module, .. } => module.as_deref().unwrap_or(""),
            SymbolKind::Struct { id, .. } | SymbolKind::Enum { id, .. } => &id.module,
        }
    }

    /// type-system: "Top-Level Names Resolve by Level": a package import of the name, then the
    /// module scope, then the package, the star and path imports, and the default imports;
    /// the first level with a candidate decides.
    #[test]
    fn a_name_resolves_in_the_first_level_that_declares_it() {
        let levels = [
            (ImportLevel::Default, "kotlin/io/Console"),
            (ImportLevel::Star, "lib/star"),
            (ImportLevel::Package, "app/names"),
        ];
        let mut env = ScopeStack::new();
        for (level, module) in levels {
            env.define_import_at(level, module, "label", function("label", module));
            assert_eq!(module_of(env.lookup("label").unwrap()), module);
            assert_eq!(
                module_of(env.resolve("label", Span::dummy()).unwrap()),
                module
            );
        }
        // The file's own declaration comes before its package's.
        env.define(function("label", "app/main")).unwrap();
        assert_eq!(module_of(env.lookup("label").unwrap()), "app/main");
        assert!(env.resolves_at_module_level("label"));
        // A package import of the name comes before the file's own declaration.
        env.define_import_at(
            ImportLevel::Explicit,
            "lib/text",
            "label",
            function("label", "lib/text"),
        );
        assert_eq!(module_of(env.lookup("label").unwrap()), "lib/text");
        assert_eq!(
            module_of(env.resolve("label", Span::dummy()).unwrap()),
            "lib/text"
        );
        assert!(!env.resolves_at_module_level("label"));
        // A local comes before everything.
        env.enter_scope();
        env.define(Symbol::variable(
            "label",
            Type::Bool,
            Mutability::Val,
            Span::dummy(),
        ))
        .unwrap();
        assert_eq!(env.lookup("label").unwrap().ty(), Type::Bool);
        assert!(env.resolves_to_local("label"));
    }

    /// type-system: "Two star imports of one name": two files of one level are ambiguous at
    /// the use, and a higher level that declares the name hides the ambiguity.
    #[test]
    fn two_candidates_of_the_deciding_level_are_ambiguous() {
        let mut env = ScopeStack::new();
        env.define_import_at(
            ImportLevel::Star,
            "a/lib",
            "helper",
            function("helper", "a/lib"),
        );
        env.define_import_at(
            ImportLevel::Star,
            "b/lib",
            "helper",
            function("helper", "b/lib"),
        );
        // The same file reached twice at one level is one candidate.
        env.define_import_at(
            ImportLevel::Star,
            "b/lib",
            "helper",
            function("helper", "b/lib"),
        );
        assert!(env.lookup("helper").is_none());
        let error = env.resolve("helper", Span::dummy()).unwrap_err();
        assert_eq!(error.code(), "E4012");
        match error {
            TypeError::AmbiguousImport { modules, .. } => assert_eq!(modules, ["a/lib", "b/lib"]),
            other => panic!("{:?}", other),
        }
        // An ambiguity of a lower level does not matter once a higher one declares the name.
        env.define_import_at(
            ImportLevel::Package,
            "app/names",
            "helper",
            function("helper", "app/names"),
        );
        assert_eq!(module_of(env.lookup("helper").unwrap()), "app/names");
        // Two package imports of one name are ambiguous, whatever the file declares.
        env.define(function("helper", "app/main")).unwrap();
        env.define_import_at(
            ImportLevel::Explicit,
            "x/a",
            "helper",
            function("helper", "x/a"),
        );
        env.define_import_at(
            ImportLevel::Explicit,
            "x/b",
            "helper",
            function("helper", "x/b"),
        );
        assert_eq!(
            env.resolve("helper", Span::dummy()).unwrap_err().code(),
            "E4012"
        );
    }

    /// A type and a value of one name are looked up apart, each in its first level, and an
    /// aliased import is found under its alias while its symbol keeps its declared name.
    #[test]
    fn types_values_and_aliases_through_the_levels() {
        let mut env = ScopeStack::new();
        let order = |module: &str| {
            Symbol::struct_decl(
                NominalId::new(module, "Order"),
                Visibility::Public,
                None,
                Span::dummy(),
            )
        };
        // A function of the package and a type of a star import share a name.
        env.define_import_at(
            ImportLevel::Package,
            "app/names",
            "Order",
            function("Order", "app/names"),
        );
        env.define_import_at(
            ImportLevel::Star,
            "shop/models",
            "Order",
            order("shop/models"),
        );
        assert_eq!(module_of(env.lookup("Order").unwrap()), "app/names");
        assert_eq!(module_of(env.lookup_type("Order").unwrap()), "shop/models");
        assert!(env.ambiguous_type("Order").is_none());
        env.define_import_at(
            ImportLevel::Star,
            "old/models",
            "Order",
            order("old/models"),
        );
        assert!(env.lookup_type("Order").is_none());
        assert_eq!(
            env.ambiguous_type("Order"),
            Some(vec!["shop/models".to_string(), "old/models".to_string()])
        );
        // An aliased package import: found under the alias, declared under its own name.
        env.define_import_at(
            ImportLevel::Explicit,
            "shop/models",
            "O",
            order("shop/models"),
        );
        let aliased = env.lookup_type("O").unwrap();
        assert_eq!(aliased.name, "Order");
        assert!(matches!(
            env.lookup_constructor("O").unwrap().kind,
            SymbolKind::Struct { .. }
        ));
        assert!(
            env.lookup_constructor("Order").is_none(),
            "ambiguous at its level"
        );
        // A package import of a type wins over the file's own type of the name.
        env.define(order("app/main")).unwrap();
        assert_eq!(module_of(env.lookup_type("Order").unwrap()), "app/main");
        env.define_import_at(
            ImportLevel::Explicit,
            "x/models",
            "Order",
            order("x/models"),
        );
        assert_eq!(module_of(env.lookup_type("Order").unwrap()), "x/models");
        assert_eq!(
            module_of(env.lookup_constructor("Order").unwrap()),
            "x/models"
        );
    }

    #[test]
    fn test_unresolved_symbol_e4001() {
        let env = ScopeStack::new();
        let err = env.resolve("undefined_var", Span::dummy()).unwrap_err();
        assert_eq!(err.code(), "E4001");
    }
}
