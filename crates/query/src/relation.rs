//! What a module supplies: named tables of facts, and how to look things up.

use crate::net::{Net, Seen};
use aperture_model::{Error, Limits, Result, Progress};
use std::sync::Arc;
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};

/// A finite binary64 value. Normalizing zero gives equal reals identical bits.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Real(f64);
impl Real {
    pub(crate) fn new(n: f64) -> Option<Self> {
        n.is_finite().then_some(Self(if n == 0.0 { 0.0 } else { n }))
    }
    pub fn get(self) -> f64 { self.0 }
    pub(crate) fn integer(self) -> Option<i64> {
        if self.0.fract() != 0.0 { return None; }
        i64::try_from(self.0 as i128).ok()
    }
    fn cmp_int(self, n: i64) -> Ordering {
        // A saturating i128 cast stays outside the i64 range on overflow.
        (self.0 as i128).cmp(&i128::from(n)).then_with(|| self.0.fract().partial_cmp(&0.0).unwrap())
    }
}
impl std::fmt::Display for Real {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "{:?}", self.0) }
}

/// One value in a fact. Things (functions, commits, places) are numbers that
/// mean something only to the relations that share them.
#[derive(Clone, Debug)]
pub enum Val { Id(u32), Int(i64), Real(Real), Text(Arc<str>), /// There is a value, and nobody knows which. Every condition on it is
    /// possibly so, and possibly not.
    Unknown }
impl PartialEq for Val {
    fn eq(&self, other: &Self) -> bool { self.cmp(other).is_eq() }
}
impl Eq for Val {}
impl PartialOrd for Val {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
}
impl Ord for Val {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Id(a), Self::Id(b)) => a.cmp(b),
            (Self::Int(a), Self::Int(b)) => a.cmp(b),
            (Self::Real(a), Self::Real(b)) => a.get().total_cmp(&b.get()),
            (Self::Real(a), Self::Int(b)) => a.cmp_int(*b),
            (Self::Int(a), Self::Real(b)) => b.cmp_int(*a).reverse(),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            _ => self.kind().cmp(&other.kind()),
        }
    }
}
impl Hash for Val {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.kind().hash(state);
        match self {
            Self::Id(i) => i.hash(state),
            Self::Int(i) => i.hash(state),
            Self::Real(r) => match r.integer() {
                Some(i) => i.hash(state),
                None => r.get().to_bits().hash(state),
            },
            Self::Text(t) => t.hash(state),
            Self::Unknown => {}
        }
    }
}
impl Val {
    pub(crate) fn kind(&self) -> u8 {
        match self { Self::Id(_) => 0, Self::Int(_) | Self::Real(_) => 1, Self::Text(_) => 2, Self::Unknown => 3 }
    }
    /// Non-finite inputs have no numeric value in the query language.
    pub fn real(n: f64) -> Val { Real::new(n).map_or(Self::Unknown, Self::Real) }
    pub fn text(s: &str) -> Val { Val::Text(s.into()) }
    pub fn id(&self) -> Option<u32> { if let Val::Id(i) = self { Some(*i) } else { None } }
}

/// Is this column looked at? With nothing said, all are; what is not may hold
/// anything.
pub fn wants(want: &[bool], c: usize) -> bool { want.get(c).is_none_or(|w| *w) }

/// Takes one fact, and whether it is certain or only a guess.
pub type Take<'a> = &'a mut dyn FnMut(&[Val], bool);

pub trait Relation {
    fn name(&self) -> &str;
    fn columns(&self) -> &[&'static str];
    /// Roughly how many facts one lookup returns when these columns are
    /// known; `None` if it cannot be asked that way.
    fn cost(&self, known: &[bool]) -> Option<f64>;
    /// An equality filter is about to execute. A relation can prepare an
    /// index after repeated uses without doing work during cost estimation.
    fn prepare_filter(&self, _column:usize) {}
    /// Every fact that agrees with the known values. The same fact may come
    /// twice; it is certain if it is so once. For `want`, see [`wants`].
    fn rows(&self, known: &[Option<Val>], want: &[bool], take: Take) -> Result<()>;
    /// The column that may hold [`Val::Unknown`]. It is not asked with a value
    /// for that column.
    fn open(&self) -> Option<usize> { None }
    /// All of a relation between two things, if it is kept that way.
    fn net(&self) -> Result<Option<&Net>> { Ok(None) }
    /// Of a relation that starts from one thing: those that it links this one
    /// to. The same as `rows`, for when millions are asked for. False if it
    /// has no such way.
    fn links(&self, _thing: u32, _take: &mut dyn FnMut(u32, bool)) -> Result<bool> { Ok(false) }
    /// Which things to go on from first when many links are followed: those of
    /// the lowest rank. It never changes what there is to find, only what is
    /// found should the relation give up at some point.
    fn rank(&self, _thing: u32) -> u32 { 0 }
    /// A search of its own begins: what one may cost starts anew.
    fn begin(&self) {}
    /// Did the relation give up at some point since? Then what was not found
    /// may still be there.
    fn gave_up(&self) -> bool { false }
}

/// The facts of one version of a project.
#[derive(Default)]
pub struct Database<'a> { index:std::cell::OnceCell<rustc_hash::FxHashMap<String,usize>>, relations: Vec<Box<dyn Relation + 'a>>, pub limits: Limits, pub progress: Progress }
impl<'a> Database<'a> {
    pub(crate) fn incomplete(&self) -> bool { self.relations.iter().any(|r| r.gave_up()) }
    /// Substitute an equivalent lookup strategy in this private query database.
    pub(crate) fn replace(&mut self, r:impl Relation+'a){
        let slot=self.relations.iter_mut().find(|p|p.name()==r.name()).expect("registered relation");
        *slot=Box::new(r);
    }
    pub fn add(&mut self, r: impl Relation + 'a) -> &mut Self { self.index.take(); self.relations.push(Box::new(r)); self }
    pub fn get(&self, name: &str) -> Result<&(dyn Relation + 'a)> {
        // The first supplier usually contains the graph's primary table.
        // Other relations can follow hundreds of lazy assertion columns.
        if let Some(first) = self.relations.first() && first.name() == name {
            return Ok(&**first);
        }
        let index = self.index.get_or_init(|| {
            let mut by_name = rustc_hash::FxHashMap::default();
            by_name.reserve(self.relations.len());
            for (i, relation) in self.relations.iter().enumerate() {
                by_name.entry(relation.name().to_owned()).or_insert(i);
            }
            by_name
        });
        index.get(name).map(|&i| &*self.relations[i]).ok_or_else(|| {
            let known: Vec<&str> = self.relations.iter().map(|r| r.name()).collect();
            Error::not_found(format!("relation `{name}`; available: {}", known.join(", ")))
        })
    }
    /// The cost of the cheapest way to look up with these columns known.
    pub fn cost(&self, name: &str, known: &[bool]) -> Result<Option<f64>> {
        let r = self.get(name)?;
        let given: Vec<usize> = (0..known.len()).filter(|i| known[*i]).collect();
        Ok((0..1u32 << given.len()).filter_map(|pick| { let mut m = vec![false; known.len()]; for (p, g) in given.iter().enumerate() { m[*g] = pick >> p & 1 == 1; } r.cost(&m) }).min_by(f64::total_cmp))
    }
    /// The links of one thing after another, in one direction.
    pub fn link(&self, name: &str, back: bool) -> Result<Link<'_, 'a>> {
        let r = self.get(name)?;
        let n = r.columns().len();
        if n < 2 { return Err(Error::invalid(format!("`{name}` does not link two things"))); }
        let direct = !back && r.cost(&(0..n).map(|i| i == 0).collect::<Vec<_>>()).is_some() && r.cost(&vec![false; n]).is_none();
        Ok(Link { db: self, r, back, direct, net: r.net()? })
    }
    /// Look up with as many of the known values as the relation can use, and
    /// check the others here. An unknown value may be the one that is asked
    /// for.
    pub fn lookup(&self, name: &str, known: &[Option<Val>], want: &[bool], take: Take) -> Result<()> {
        // To ask for what nobody knows is to ask for all.
        if known.contains(&Some(Val::Unknown)) { let known: Vec<_> = known.iter().map(|k| k.clone().filter(|v| *v != Val::Unknown)).collect(); return self.lookup(name, &known, want, &mut |r, _| take(r, false)); }
        let r = self.get(name)?;
        if r.columns().len() != known.len() { return Err(Error::invalid(format!("`{name}` has the columns {}", r.columns().join(", ")))); }
        let n = known.len();
        let open = r.open();
        // Single-key property and adjacency reads dominate joins. Use the
        // same cost comparison as the subset planner, without heap masks.
        if n<=16 && open.is_none_or(|c|known[c].is_none())
            && let Some(key)=known.iter().position(Option::is_some)
            && known[key+1..].iter().all(Option::is_none) {
            let mut mask=[false;16];
            let scan=r.cost(&mask[..n]);
            mask[key]=true;
            if r.cost(&mask[..n]).is_some_and(|bound|scan.is_none_or(|full|bound<full)){
                for (i,required) in mask[..n].iter_mut().enumerate(){*required|=wants(want,i);}
                return r.rows(known,&mask[..n],take);
            }
        }
        let given: Vec<usize> = (0..n).filter(|i| known[*i].is_some() && open != Some(*i)).collect();
        let mut best: Option<(f64, u32)> = None;
        for pick in 0..1u32 << given.len() {
            let mask: Vec<bool> = (0..n).map(|i| given.iter().position(|g| *g == i).is_some_and(|p| pick >> p & 1 == 1)).collect();
            if let Some(c) = r.cost(&mask) && best.is_none_or(|b| c < b.0) { best = Some((c, pick)); }
        }
        let Some((_, pick)) = best else { return Err(Error::invalid(format!("`{name}` cannot be listed as a whole; it needs more known values"))) };
        let ask: Vec<Option<Val>> = (0..n).map(|i| given.iter().position(|g| *g == i).filter(|p| pick >> p & 1 == 1).and(known[i].clone())).collect();
        let all = pick.count_ones() as usize == given.len() && open.is_none_or(|c| known[c].is_none());
        let want: Vec<bool> = (0..n).map(|i| wants(want, i) || known[i].is_some()).collect();
        r.rows(&ask, &want, &mut |row, sure| if all || known.iter().zip(row).all(|(k, v)| k.as_ref().is_none_or(|k| k == v || *v == Val::Unknown)) { take(row, sure && (all || open.is_none_or(|c| known[c].is_none() || row[c] != Val::Unknown))) })
    }
}

/// See [`Database::link`].
pub struct Link<'d, 'a> { db: &'d Database<'a>, r: &'d (dyn Relation + 'a), back: bool, direct: bool, net: Option<&'d Net> }
impl Link<'_, '_> {
    /// Is it all there already, so that nobody has to remember it?
    pub fn at_hand(&self) -> bool { self.net.is_some() }
    pub fn of(&self, i: u32, take: &mut dyn FnMut(u32, bool)) -> Result<()> {
        if let Some(n) = self.net { n.each(i, self.back, take); return Ok(()); }
        if self.direct && self.r.links(i, take)? { return Ok(()); }
        let mut known = vec![None; self.r.columns().len()];
        known[self.back as usize] = Some(Val::Id(i));
        self.db.lookup(self.r.name(), &known, &[true, true, false], &mut |r, s| if let Some(j) = r[!self.back as usize].id() { take(j, s) })
    }
    /// The same for a walk, which wants each thing only once: it may leave out
    /// what it gave already.
    pub fn spread(&self, i: u32, seen: &mut Seen, take: &mut dyn FnMut(u32, bool)) -> Result<()> {
        match self.net { Some(n) => { n.spread(i, self.back, seen, take); Ok(()) } None => self.of(i, take) }
    }
}


#[cfg(test)]
mod lookup_tests {
    use super::{Database, Relation, Result, Take, Val};
    use std::cell::Cell;

    struct Named<'a>(&'static str, &'a Cell<usize>, i64);
    impl Relation for Named<'_> {
        fn name(&self) -> &str {
            self.1.set(self.1.get()+1);
            self.0
        }
        fn columns(&self)->&[&'static str]{ &["x"] }
        fn cost(&self,_:&[bool])->Option<f64>{Some(1.0)}
        fn rows(&self,_:&[Option<Val>],_:&[bool],take:Take)->Result<()>{
            take(&[Val::Int(self.2)],true);
            Ok(())
        }
    }
    #[test]
    fn lookup_does_not_rescan_columns_and_keeps_registration_order(){
        let calls=Cell::new(0);
        let mut db=Database::default();
        db.add(Named("first",&calls,0));
        for i in 0..128{db.add(Named("column",&calls,i));}
        db.add(Named("last",&calls,99));
        db.get("last").unwrap();
        calls.set(0);
        for _ in 0..100{db.get("last").unwrap();}
        assert!(calls.get()<=100);
        db.add(Named("late",&calls,4));
        assert!(db.get("late").is_ok());
        let value=|db:&Database| {
            let mut out=Val::Unknown;
            db.get("column").unwrap().rows(&[None],&[true],&mut |r,_|out=r[0].clone()).unwrap();
            out
        };
        assert_eq!(value(&db),Val::Int(0));
        db.replace(Named("column",&calls,77));
        assert_eq!(value(&db),Val::Int(77));
    }
}
