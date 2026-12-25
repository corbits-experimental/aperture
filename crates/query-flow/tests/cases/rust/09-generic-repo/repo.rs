pub struct Repository<T> {
    items: Vec<T>,
}

impl<T: Clone> Repository<T> {
    pub fn new() -> Self {
        Repository { items: Vec::new() }
    }

    pub fn insert(&mut self, item: T) -> usize {
        self.items.push(item);
        self.items.len() - 1
    }

    pub fn find(&self, index: usize) -> Option<T> {
        self.items.get(index).cloned()
    }
}
