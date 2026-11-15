#[inline(never)]
fn partition(arr: &mut [i64], low: isize, high: isize) -> isize {
    let pivot = arr[high as usize];
    let mut i = low - 1;
    let mut j = low;
    while j < high {
        if arr[j as usize] <= pivot {
            i += 1;
            arr.swap(i as usize, j as usize);
        }
        j += 1;
    }
    arr.swap((i + 1) as usize, high as usize);
    i + 1
}

fn quicksort(arr: &mut [i64], low: isize, high: isize) {
    if low < high {
        let pi = partition(arr, low, high);
        quicksort(arr, low, pi - 1);
        quicksort(arr, pi + 1, high);
    }
}

fn main() {
    let n = 1000000;
    let mut arr = vec![0i64; n];

    let mut seed: i64 = 123456789;
    for i in 0..n {
        seed = (seed * 1103515245 + 12345) % 2147483648;
        if seed < 0 { seed = -seed; }
        arr[i] = seed;
    }

    quicksort(&mut arr, 0, (n - 1) as isize);

    let first = arr[0];
    let mid = arr[n / 2];
    let last = arr[n - 1];
    let checksum = (first + mid + last) % 1000000;
    println!("QuickSort Complete: checksum={}", checksum);
}
