//! Custom binary heap supporting arbitrary `less` comparators — port of
//! `go.atoms.co/lib/container.Heap`. Go's heap is a min-heap with caller-supplied `Less`.
//!
//! We implement a simple binary heap over `Vec<T>` with a stored comparator. The small sizes
//! we use in the allocation engine make asymptotics uninteresting; correctness matches Go.

pub struct Heap<T> {
    data: Vec<T>,
    less: Box<dyn Fn(&T, &T) -> bool>,
}

impl<T> Heap<T> {
    pub fn new<F>(less: F) -> Self
    where
        F: Fn(&T, &T) -> bool + 'static,
    {
        Self {
            data: Vec::new(),
            less: Box::new(less),
        }
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn push(&mut self, value: T) {
        self.data.push(value);
        self.sift_up(self.data.len() - 1);
    }

    pub fn pop(&mut self) -> Option<T> {
        let n = self.data.len();
        if n == 0 {
            return None;
        }
        self.data.swap(0, n - 1);
        let ret = self.data.pop();
        if !self.data.is_empty() {
            self.sift_down(0);
        }
        ret
    }

    fn sift_up(&mut self, mut i: usize) {
        while i > 0 {
            let parent = (i - 1) / 2;
            if (self.less)(&self.data[i], &self.data[parent]) {
                self.data.swap(i, parent);
                i = parent;
            } else {
                break;
            }
        }
    }

    fn sift_down(&mut self, mut i: usize) {
        let n = self.data.len();
        loop {
            let left = 2 * i + 1;
            if left >= n {
                break;
            }
            let right = left + 1;
            let mut smallest = left;
            if right < n && (self.less)(&self.data[right], &self.data[left]) {
                smallest = right;
            }
            if (self.less)(&self.data[smallest], &self.data[i]) {
                self.data.swap(i, smallest);
                i = smallest;
            } else {
                break;
            }
        }
    }
}
