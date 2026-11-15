struct Node {
    left: Option<Box<Node>>,
    right: Option<Box<Node>>,
    val: i64,
}

fn create_node(depth: usize, val: i64) -> Box<Node> {
    if depth > 0 {
        Box::new(Node {
            left: Some(create_node(depth - 1, val * 2)),
            right: Some(create_node(depth - 1, val * 2 + 1)),
            val,
        })
    } else {
        Box::new(Node {
            left: None,
            right: None,
            val,
        })
    }
}

fn check_tree(n: &Node) -> i64 {
    let l = match &n.left {
        Some(ref left) => check_tree(left),
        None => 0,
    };
    let r = match &n.right {
        Some(ref right) => check_tree(right),
        None => 0,
    };
    n.val + l - r
}

fn run_tree_bench(depth: usize, iters: usize) -> i64 {
    let mut total = 0i64;
    for i in 0..iters {
        let root = create_node(depth, (i + 1) as i64);
        total += check_tree(&root);
    }
    total
}

fn main() {
    let depth = 14;
    let iters = 10;
    let chk = run_tree_bench(depth, iters);
    println!("Tree Alloc Complete: checksum={}", chk);
}
