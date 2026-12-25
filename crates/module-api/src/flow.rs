//! What each kind of syntax node does when it runs: in which order its parts
//! are evaluated and where their values go. A language describes its grammar
//! with one table of [`Form`]s; the algorithms that read it know no language.

/// Where to find a part of a node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Field(&'static str),
    /// Among the named children, comments left out.
    Nth(usize),
    Kind(&'static str),
    Missing,
}
/// From where on a name declared in a block is known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hoist {
    /// After its declaration, which may hide an earlier one of the same block.
    No,
    /// In the whole file if declared at the top, otherwise after the declaration.
    Top,
    Block,
    Function,
}
/// Whether a loop declares its target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fresh { Always, Never, /// If one of these words is there.
    Word(&'static [&'static str]) }
/// Where a function's name is known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Named {
    /// In the whole block, before it too.
    Block,
    /// From here on, like an assigned variable.
    Here,
    /// Only in the function itself.
    Inside,
    /// Nowhere: a method.
    Nowhere,
}
/// How a [`Form::Switch`] behaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cases {
    /// The end of one case runs into the next.
    pub fall: bool,
    /// `break` leaves it.
    pub breaks: bool,
    /// One of the cases always applies.
    pub complete: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    /// Nothing runs: types, comments, labels.
    Skip,
    /// A value that depends on nothing here.
    Constant,
    Name,
    /// Stands for its last part: parentheses, casts, a sequence, a statement.
    Pass,
    /// A path of names, `a.b`, that means a new name when it has one part.
    Dotted,
    /// Makes a value from its parts: operators, templates. As the target of
    /// an assignment it means what a pointer points to.
    Operate,
    /// Runs its right side only if the operator, one of
    /// `Vocabulary::short_circuit`, asks for it; otherwise `Operate`.
    Binary { left: Part, right: Part },
    /// Conditions that must all hold.
    All,
    /// A value that holds its parts, by position; `list` stands for its only
    /// part when it has one.
    Build { list: bool },
    /// A pattern or value of a named type, whose name is not a part. With a
    /// `body` it is what that is.
    Typed { name: Part, body: Part },
    /// A part with a name: `key: value`, a named argument.
    Pair { key: Part, value: Part },
    /// `{a}` for `{a: a}`.
    Shorthand,
    /// `...a`, both ways. Alone among parameters: those after it are given by
    /// name.
    Spread,
    /// Gives an object the parts that are not written beside it.
    Fill,
    /// A target with a value for when none is given.
    Default { target: Part, value: Part },
    /// Patterns that each get the whole value: `a | b`, `n @ 1..5`.
    Every,
    Member { object: Part, name: Part },
    Element { object: Part, index: Part },
    /// A range of the elements of its first part.
    Slice,
    /// A reference to a place; one that can be written through has the part.
    Reference { value: Part, mutable: Part },
    Call { callee: Part, arguments: Part },
    Arguments,
    /// A call whose arguments the grammar leaves as bare tokens.
    Macro { name: Part, body: Part },
    /// Also with an operator, `a += b`.
    Assign { target: Part, value: Part },
    /// Adds a value to an object: `c <- v`.
    Put { object: Part, value: Part },
    /// `a++`
    Update(Part),
    /// Statements that declare names, found by [`Hoist`].
    Declarations(Hoist),
    Declare { target: Part, value: Part, otherwise: Part, hoist: Hoist },
    /// Names that belong to an outer function; `top` for the file.
    Elsewhere { top: bool },
    /// A condition that binds names if it holds.
    Matches { target: Part, value: Part },
    /// Statements with their own names.
    Block,
    /// Statements without.
    Group,
    If { init: Part, test: Part, then: Part, otherwise: Part },
    /// An `if` that is a part of a chain or of a comprehension.
    ElseIf { test: Part, then: Part },
    /// `test` may be a head that holds the parts itself.
    Loop { init: Part, test: Part, step: Part, body: Part, otherwise: Part, body_first: bool },
    /// Takes one element after another; `keys` is the word that makes it take
    /// names instead.
    Each { target: Part, source: Part, body: Part, otherwise: Part, keys: &'static str, fresh: Fresh },
    Comprehension { body: Part },
    /// Cases are parts of `body`, or of the node itself without one.
    Switch { init: Part, subject: Part, alias: Part, body: Part, cases: Cases },
    /// `test` binds names if `binds`; everything after the test is the body.
    /// The guard may be a part of the test.
    Case { test: Part, guard: Part, binds: bool },
    /// What runs when nothing else did.
    Otherwise,
    /// Its other parts are `Catch`, `Otherwise` and `Finally`.
    Try { body: Part },
    /// Without a test it takes everything.
    Catch { target: Part, test: Part },
    Finally,
    /// Runs code of the values' own when it ends, which may stop an error.
    With { items: Part, body: Part },
    Return, Break, Continue, Throw, Goto, Fallthrough,
    Await,
    /// Hands a value out and gets another back.
    Yield,
    /// Returns from the function if the value is an error.
    Propagate,
    /// The call runs when the function ends.
    Defer,
    Label { name: Part, body: Part },
    /// `own`: it has its own [`Flow::own`] names.
    /// `lone`: a parameter written without a list. `results`: variables whose
    /// last value is given back.
    Function { name: Part, receiver: Part, lone: Part, parameters: Part, results: Part, body: Part, named: Named, own: bool },
    /// `many`: takes all that are left.
    Parameter { target: Part, value: Part, receiver: bool, many: bool },
    /// Its body runs in place; `private`: names in it are not seen by functions in it.
    Class { name: Part, body: Part, private: bool },
    /// Runs apart from the code around it: a field's first value.
    Later { name: Part, value: Part },
    /// Code whose effect cannot be told: `with (x)` in JavaScript.
    Unknown,
}
/// What is known about a macro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Expands {
    /// Uses its arguments like a function. Here and below, text among them
    /// may name variables in braces.
    Call,
    /// Makes text or a list from them.
    Text, List,
    /// Uses them, and never goes on.
    Stop,
    /// Uses them, and may or always leave the function with a result.
    MayReturn,
    Return,
}

pub struct Flow {
    pub forms: &'static [(&'static [&'static str], Form)],
    /// Kinds whose own evaluation can fail, besides calls.
    pub fails: &'static [&'static str],
    /// Operators that cannot, among those kinds.
    pub safe: &'static [&'static str],
    /// Functions that do not come back; `true` if no other can have the name.
    pub stops: &'static [(&'static str, bool)],
    /// Functions that run text as code or reach variables by name.
    pub evals: &'static [&'static str],
    pub macros: &'static [(&'static str, Expands)],
    /// Methods of a value that is still to come that take its error if they are
    /// given at least so many functions, as `catch` does; and those whose
    /// function runs in any case.
    pub rescues: &'static [(&'static str, usize)],
    pub finishes: &'static [&'static str],
    /// The function that ends an error in a deferred call.
    pub recover: &'static str,
    /// Names each function has without declaring them, and whether they hold
    /// its arguments.
    pub own: &'static [(&'static str, bool)],
    /// Objects, or types of them, whose keys are values, not names of parts.
    pub keyed: &'static [&'static str],
    /// Marks an access that is skipped, with all that follows, on no value.
    pub optional: &'static [&'static str],
    /// Operators that reach through a pointer or make one.
    pub pointer: &'static str,
    pub address: &'static str,
    /// Kinds of types whose values are not copied when they are given to a
    /// function; empty if none are.
    pub shares: &'static [&'static str],
    /// Operators that need both sides, one side, and the opposite.
    pub and: &'static str,
    pub or: &'static str,
    pub not: &'static str,
    /// Operators that only say something about their sides, as `==` does.
    pub asks: &'static [&'static str],
    /// What runs the constructor of the base type when it is called, as
    /// `super` does; empty if there is no such word.
    pub base: &'static str,
    /// Methods that test what they are given, as `includes` does; `true` if
    /// also what they are called on, as `isdigit` does.
    pub checks: &'static [(&'static str, bool)],
    /// Names of a first parameter that is the object a method is called on.
    pub this: &'static [&'static str],
    /// Parts that only count what else is in an object, and whether they do
    /// so in every object, not only in lists.
    pub counts: &'static [(&'static str, bool)],
    /// A definition together with functions that are called with what it
    /// defines, and give what its name stands for then; and those functions.
    pub decorated: Option<(&'static str, &'static str)>,
    /// A parameter that takes all named arguments that are left.
    pub names_left: Option<&'static str>,
    /// The word that declares a name for the whole function.
    pub whole: &'static str,
    /// The operator that takes a part out of its object.
    pub remove: &'static str,
    /// Kinds of nodes that name a label.
    pub labels: &'static [&'static str],
    /// Conditions that always and never hold.
    pub always: &'static [&'static str],
    pub never: &'static [&'static str],
    /// The last expression of a block is its value.
    pub tail: bool,
    /// An assignment evaluates its value before the parts of its target.
    pub value_first: bool,
    /// A loop over a map gets a name and a value each time, as `[k, v]`.
    pub pairs: bool,
    /// Kinds of code with a second value that says if there was a first, as in
    /// `x, ok := m[k]`.
    pub found: &'static [&'static str],
    /// Assigning a name anywhere in a function declares it there.
    pub assigned: bool,
    /// Is this name in a pattern a constant, not a new variable?
    pub constant: fn(&str) -> bool,
}
impl Flow {
    /// Knows nothing; every node counts as unknown code.
    pub const NONE: Flow = Flow {
        forms: &[], fails: &[], safe: &[], stops: &[], evals: &[], macros: &[], rescues: &[], finishes: &[], recover: "", own: &[], keyed: &[], optional: &[], pointer: "", address: "", shares: &[], and: "", or: "", not: "",
        asks: &[], checks: &[], base: "",
        this: &[], counts: &[], decorated: None, names_left: None, whole: "", remove: "",
        labels: &[], always: &[], never: &[], tail: false, value_first: false, pairs: false, found: &[], assigned: false, constant: |_| false,
    };
}
