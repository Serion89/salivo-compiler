struct TaskRuntime {
    ready_queue: Vec<i64>,
    head: usize,
    tail: usize,
    capacity: usize,
}

impl TaskRuntime {
    fn new(cap: usize) -> Self {
        Self {
            ready_queue: vec![0; cap],
            head: 0,
            tail: 0,
            capacity: cap,
        }
    }

    #[inline(always)]
    fn spawn(&mut self, val: i64) -> usize {
        let tid = self.tail;
        self.ready_queue[self.tail] = val;
        self.tail = (self.tail + 1) % self.capacity;
        tid
    }

    #[inline(always)]
    fn poll(&mut self) -> i64 {
        let val = self.ready_queue[self.head];
        self.head = (self.head + 1) % self.capacity;
        val
    }
}

#[inline(never)]
fn run_tasks(count: usize) -> i64 {
    let mut rt = TaskRuntime::new(65536);
    let mut sum = 0i64;
    for i in 0..count {
        let _tid = rt.spawn((i + 1) as i64);
        let res = rt.poll();
        sum += res % 100;
    }
    sum
}

fn main() {
    let count = 50000;
    let res = run_tasks(count);
    println!("Task Dispatch Complete: sum={}", res);
}
