package main
import ("fmt";"time")
func producer(ch chan int, n int) {
    for i := 0; i < n; i++ { ch <- i }
}
func consumer(ch chan int, n int, done chan int64) {
    var sum int64
    for i := 0; i < n; i++ { sum += int64(<-ch) }
    done <- sum
}
func main() {
    n := 200000
    ch := make(chan int, 1024)
    done := make(chan int64)
    t0 := time.Now()
    go producer(ch, n)
    go consumer(ch, n, done)
    sum := <-done
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", e, sum)
}
