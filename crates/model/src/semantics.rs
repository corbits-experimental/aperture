//! The rules of a programming language, as data. Each language module supplies
//! its own; whoever links, compares or judges code asks for these and never
//! for the language by name.

/// Languages differ here in ways that a syntax tree does not show.
/// [`Semantics::DEFAULT`] is what holds where nothing is known.
#[derive(Debug)]
pub struct Semantics {
    // Names.
    /// Words for the object that a method runs on: `this`, `self`.
    pub instance: &'static [&'static str],
    /// Words for the type that a method belongs to: `Self`, `cls`.
    pub class: &'static [&'static str],
    /// Words, or calls, for what that type inherits: `super`.
    pub parent: &'static [&'static str],
    /// Words that begin a path at a module: `crate`.
    pub roots: &'static [&'static str],
    /// What stands between the parts of a path to a type.
    pub separator: &'static str,
    /// The constructor, where it is a method with a fixed name.
    pub constructor: Option<&'static str>,
    /// Files that stand for their directory, without the extension: `mod`.
    pub index_files: &'static [&'static str],
    /// Extensions of the files that configure packages and import resolution.
    pub settings: &'static [&'static str],
    /// Names that begin so are not for others: `_`.
    pub hidden: Option<char>,
    /// Words before a definition that only say who may reach it.
    pub visibility: &'static [&'static str],

    // Modules.
    /// Files of one directory see each other's names without an import.
    pub shared: bool,
    /// Other languages whose names for all files, such as the custom properties
    /// of a style sheet, this one can use.
    pub sees: &'static [&'static str],
    /// May a type and a function, or a macro, have one name and nothing to do
    /// with each other?
    pub separate_names: bool,
    /// Whether an import depends on where a name is defined rather than on the
    /// module that passes it on. True where that module is not run for it.
    pub sees_through: bool,
    /// May a module stand for itself, as after `import * as m`? Where it only
    /// comes before what is in it (`m::run`), a name that stands alone is
    /// something else.
    pub modules_are_values: bool,

    // Types.
    /// Types are gone when the program runs, and what only imports them too.
    pub types_vanish: bool,
    /// Does an interface that is declared again add to the first, or to the
    /// class of that name?
    pub declarations_merge: bool,
    /// Is the name of a type without fields also its only value?
    pub unit_types: bool,
    /// Two spellings of one type: `interface{}` and `any`. What comes first is
    /// written as what comes second where declarations are compared.
    pub spellings: &'static [(&'static str, &'static str)],
    pub subtyping: Subtyping,
    /// Which of several ancestors a member is taken from.
    pub ancestors: Ancestors,
    /// Whether a call of `x.name()` is one of the part `name`, whatever that
    /// holds. Where parts are not declared, only the function in it counts.
    pub parts_are_called: bool,
    /// In `T{key: x}` the key is a value, unless `T` has a part of that name.
    pub keys_are_values: bool,
    /// How the names of functions begin that a test run calls by name.
    pub test_names: &'static [&'static str],
    /// What a comment says before the name of a function that something else
    /// calls, such as assembly.
    pub called_from_outside: &'static [&'static str],
    /// Directories that are never built, but read by tests.
    pub data_dirs: &'static [&'static str],
    /// The function of a module or a type that is asked for names which are not
    /// there.
    pub any_name: Option<&'static str>,
}
impl Semantics {
    pub const DEFAULT: Semantics = Semantics {
        instance: &[], class: &[], parent: &[], roots: &[], separator: ".", constructor: None, index_files: &[], settings: &[], hidden: None, visibility: &[],
        shared: false, sees: &[], separate_names: false, sees_through: false, modules_are_values: true,
        types_vanish: false, declarations_merge: false, unit_types: false, spellings: &[], any_name: None, called_from_outside: &[], data_dirs: &[], subtyping: Subtyping::Nominal, ancestors: Ancestors::Deep, parts_are_called: true, keys_are_values: false, test_names: &[],
    };
    /// Is this a word for the object or the type that a method belongs to?
    pub fn is_receiver(&self, word: &str) -> bool { self.instance.contains(&word) || self.class.contains(&word) }
    /// Is this a word of the language rather than a name that code defines?
    pub fn is_reserved(&self, word: &str) -> bool { self.is_receiver(word) || self.parent.contains(&word) || self.roots.contains(&word) }
}

/// What makes one type a subtype of another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subtyping {
    /// Only that it says so.
    Nominal,
    /// It says so, or has all members that are asked for. An alias of an
    /// object type is as good as an interface, members can be optional, and a
    /// function may take fewer parameters than it is given.
    Structural,
    /// It has all methods that are asked for, each of exactly the same type.
    /// What it embeds gives it methods but makes it no subtype.
    MethodSets,
}

/// The order in which the ancestors of a type are asked for a member.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ancestors {
    /// All above the first one, then the next.
    Deep,
    /// By C3 linearization: none before those that extend it.
    Linear,
    /// The nearest, by the number of steps.
    Near,
}
