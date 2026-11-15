struct Channel {
    buffer: Vec<i64>,
    head: usize,
    tail: usize,
    capacity: usize,
}

impl Channel {
    fn new(cap: usize) -> Self {
        Self {
            buffer: vec![0; cap],
            head: 0,
            tail: 0,
            capacity: cap,
        }
    }

    #[inline(always)]
    fn send(&mut self, val: i64) {
        self.buffer[self.tail] = val;
        self.tail = (self.tail + 1) % self.capacity;
    }

    #[inline(always)]
    fn recv(&mut self) -> i64 {
        let val = self.buffer[self.head];
        self.head = (self.head + 1) % self.capacity;
        val
    }
}

fn run_channel_bench(count: usize) -> i64 {
    let mut ch = Channel::new(256);
    let batch = 200;
    let mut sum = 0i64;
    let mut i = 0;
    while i < count {
        let mut b = 0;
        while b < batch && (i + b) < count {
            ch.send((i + b + 1) as i64);
            b += 1;
        }
        b = 0;
        while b < batch && (i + b) < count {
            let val = ch.recv();
            sum += val % 1000;
            b += 1;
        }
        i += batch;
    }
    sum
}

fn main() {
    let count = 200000;
    let res = run_channel_bench(count);
    println!("Channel Stream Complete: sum={}", res);
}
