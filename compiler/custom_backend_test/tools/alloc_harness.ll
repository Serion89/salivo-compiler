; Allocator harness appended to a Stage 3 program's .ll: raw salivo_alloc / salivo_reallocate / salivo_deallocate
; at many sizes and alignments (the std.mem alloc functions use the C runtime allocator, not this one)
@h_sizes = private constant [12 x i64] [i64 1, i64 48, i64 4096, i64 65000, i64 65488, i64 65489, i64 65536, i64 70000, i64 262144, i64 1000000, i64 10000000, i64 100000000]
@h_aligns = private constant [5 x i64] [i64 8, i64 16, i64 32, i64 64, i64 4096]
@h_rsizes = private constant [4 x i64] [i64 5000, i64 70000, i64 3000000, i64 200000000]
@h_failfmt = private constant [38 x i8] c"FAIL code=%lld size=%lld align=%lld\0A\00\00"
@h_okfmt = private constant [14 x i8] c"harness OK %lld\0A\00"

define void @h_fail(i64 %code, i64 %size, i64 %align) noinline {
entry:
  call i32 (ptr, ...) @printf(ptr @h_failfmt, i64 %code, i64 %size, i64 %align)
  call i32 @fflush(ptr null)
  call void @_Exit(i32 1)
  unreachable
}

; byte i of a block: (i * 31 + 7) & 255
define void @h_fill(ptr %p, i64 %n) noinline {
entry:
  br label %loop
loop:
  %i = phi i64 [ 0, %entry ], [ %i2, %body ]
  %more = icmp slt i64 %i, %n
  br i1 %more, label %body, label %done
body:
  %q = getelementptr i8, ptr %p, i64 %i
  %m = mul i64 %i, 31
  %a = add i64 %m, 7
  %v = trunc i64 %a to i8
  store volatile i8 %v, ptr %q
  %i2 = add i64 %i, 1
  br label %loop
done:
  ret void
}

; the index of the first byte that differs from the pattern, or -1
define i64 @h_check(ptr %p, i64 %n) noinline {
entry:
  br label %loop
loop:
  %i = phi i64 [ 0, %entry ], [ %i2, %body ]
  %more = icmp slt i64 %i, %n
  br i1 %more, label %body, label %done
body:
  %q = getelementptr i8, ptr %p, i64 %i
  %m = mul i64 %i, 31
  %a = add i64 %m, 7
  %v = trunc i64 %a to i8
  %got = load volatile i8, ptr %q
  %same = icmp eq i8 %got, %v
  %i2 = add i64 %i, 1
  br i1 %same, label %loop, label %bad
bad:
  ret i64 %i
done:
  ret i64 -1
}

define void @h_one(i64 %size, i64 %align) noinline {
entry:
  %p = call ptr @salivo_alloc(i64 %size, i64 %align)
  %isnull = icmp eq ptr %p, null
  br i1 %isnull, label %f1, label %c2
f1:
  call void @h_fail(i64 1, i64 %size, i64 %align)
  unreachable
c2:
  %pi = ptrtoint ptr %p to i64
  %am = sub i64 %align, 1
  %low = and i64 %pi, %am
  %aok = icmp eq i64 %low, 0
  br i1 %aok, label %c3, label %f2
f2:
  call void @h_fail(i64 2, i64 %size, i64 %align)
  unreachable
c3:
  %al = call i64 @salivo_is_allocated(ptr %p)
  %live = icmp eq i64 %al, 1
  %bigsz = icmp sgt i64 %size, 65536
  %bigal = icmp sgt i64 %align, 8
  %hdr = or i1 %bigsz, %bigal
  %okl = select i1 %hdr, i1 %live, i1 true
  br i1 %okl, label %c4, label %f3
f3:
  call void @h_fail(i64 3, i64 %size, i64 %align)
  unreachable
c4:
  call void @h_fill(ptr %p, i64 %size)
  %bad = call i64 @h_check(ptr %p, i64 %size)
  %clean = icmp eq i64 %bad, -1
  br i1 %clean, label %c5, label %f4
f4:
  call void @h_fail(i64 4, i64 %size, i64 %bad)
  unreachable
c5:
  call void @salivo_deallocate(ptr %p, i64 %size, i64 %align)
  ret void
}

define void @h_realloc() noinline {
entry:
  %p0 = call ptr @salivo_alloc(i64 100, i64 8)
  call void @h_fill(ptr %p0, i64 100)
  br label %loop
loop:
  %i = phi i64 [ 0, %entry ], [ %i2, %ok ]
  %p = phi ptr [ %p0, %entry ], [ %pn, %ok ]
  %old = phi i64 [ 100, %entry ], [ %new, %ok ]
  %more = icmp slt i64 %i, 4
  br i1 %more, label %step, label %done
step:
  %sp = getelementptr [4 x i64], ptr @h_rsizes, i64 0, i64 %i
  %new = load i64, ptr %sp
  %pn = call ptr @salivo_reallocate(ptr %p, i64 %old, i64 %new, i64 8)
  %nn = icmp eq ptr %pn, null
  br i1 %nn, label %f1, label %c2
f1:
  call void @h_fail(i64 10, i64 %new, i64 8)
  unreachable
c2:
  %bad = call i64 @h_check(ptr %pn, i64 100)
  %clean = icmp eq i64 %bad, -1
  br i1 %clean, label %c3, label %f2
f2:
  call void @h_fail(i64 11, i64 %new, i64 %bad)
  unreachable
c3:
  %last = getelementptr i8, ptr %pn, i64 %new
  %lastb = getelementptr i8, ptr %last, i64 -1
  store volatile i8 99, ptr %lastb
  %rb = load volatile i8, ptr %lastb
  %rok = icmp eq i8 %rb, 99
  br i1 %rok, label %ok, label %f3
f3:
  call void @h_fail(i64 12, i64 %new, i64 8)
  unreachable
ok:
  %i2 = add i64 %i, 1
  br label %loop
done:
  call void @salivo_deallocate(ptr %p, i64 %old, i64 8)
  ret void
}

; a freed page region comes back for the next request of the same size; 1000 rounds keep the live count
define void @h_reuse() noinline {
entry:
  %a = call ptr @salivo_alloc(i64 3000000, i64 16)
  %b = call ptr @salivo_alloc(i64 3000000, i64 16)
  %same0 = icmp eq ptr %a, %b
  br i1 %same0, label %f1, label %c1
f1:
  call void @h_fail(i64 20, i64 3000000, i64 16)
  unreachable
c1:
  call void @salivo_deallocate(ptr %a, i64 3000000, i64 16)
  %c = call ptr @salivo_alloc(i64 3000000, i64 16)
  %same = icmp eq ptr %c, %a
  br i1 %same, label %c2, label %f2
f2:
  call void @h_fail(i64 21, i64 3000000, i64 16)
  unreachable
c2:
  call void @salivo_deallocate(ptr %c, i64 3000000, i64 16)
  call void @salivo_deallocate(ptr %b, i64 3000000, i64 16)
  br label %loop
loop:
  %i = phi i64 [ 0, %c2 ], [ %i2, %fr ]
  %more = icmp slt i64 %i, 1000
  br i1 %more, label %body, label %done
body:
  %p = call ptr @salivo_alloc(i64 4000000, i64 64)
  %pi = ptrtoint ptr %p to i64
  %low = and i64 %pi, 63
  %aok = icmp eq i64 %low, 0
  br i1 %aok, label %w, label %f3
f3:
  call void @h_fail(i64 22, i64 %i, i64 64)
  unreachable
w:
  store volatile i8 1, ptr %p
  %last = getelementptr i8, ptr %p, i64 3999999
  store volatile i8 2, ptr %last
  %l1 = load volatile i8, ptr %p
  %l2 = load volatile i8, ptr %last
  %ok1 = icmp eq i8 %l1, 1
  %ok2 = icmp eq i8 %l2, 2
  %ok = and i1 %ok1, %ok2
  br i1 %ok, label %fr, label %f4
f4:
  call void @h_fail(i64 23, i64 %i, i64 64)
  unreachable
fr:
  call void @salivo_deallocate(ptr %p, i64 4000000, i64 64)
  %i2 = add i64 %i, 1
  br label %loop
done:
  ret void
}


declare i64 @salivo_thread_spawn(i64, i64)
declare i64 @salivo_thread_join(i64)

; a thread frees a block another thread allocated, then allocates and frees one of its own
define i64 @h_worker(i64 %arg) {
entry:
  %p = inttoptr i64 %arg to ptr
  %bad = call i64 @h_check(ptr %p, i64 5000000)
  %clean = icmp eq i64 %bad, -1
  br i1 %clean, label %c1, label %f1
f1:
  call void @h_fail(i64 40, i64 5000000, i64 %bad)
  unreachable
c1:
  call void @salivo_deallocate(ptr %p, i64 5000000, i64 32)
  %q = call ptr @salivo_alloc(i64 5000000, i64 32)
  call void @h_fill(ptr %q, i64 5000000)
  %bad2 = call i64 @h_check(ptr %q, i64 5000000)
  %clean2 = icmp eq i64 %bad2, -1
  br i1 %clean2, label %c2, label %f2
f2:
  call void @h_fail(i64 41, i64 5000000, i64 %bad2)
  unreachable
c2:
  call void @salivo_deallocate(ptr %q, i64 5000000, i64 32)
  ret i64 42
}

define void @h_thread() noinline {
entry:
  %p = call ptr @salivo_alloc(i64 5000000, i64 32)
  call void @h_fill(ptr %p, i64 5000000)
  %pi = ptrtoint ptr %p to i64
  %t = call i64 @salivo_thread_spawn(i64 ptrtoint (ptr @h_worker to i64), i64 %pi)
  %r = call i64 @salivo_thread_join(i64 %t)
  %ok = icmp eq i64 %r, 42
  br i1 %ok, label %done, label %bad
bad:
  call void @h_fail(i64 42, i64 %r, i64 0)
  unreachable
done:
  ret void
}

define void @h_run() {
entry:
  %start = call i64 @salivo_get_active_allocations()
  br label %outer
outer:
  %i = phi i64 [ 0, %entry ], [ %i2, %inner_done ]
  %imore = icmp slt i64 %i, 12
  br i1 %imore, label %inner, label %tail
inner:
  %sp = getelementptr [12 x i64], ptr @h_sizes, i64 0, i64 %i
  %size = load i64, ptr %sp
  br label %iloop
iloop:
  %j = phi i64 [ 0, %inner ], [ %j2, %ibody ]
  %jmore = icmp slt i64 %j, 5
  br i1 %jmore, label %ibody, label %inner_done
ibody:
  %ap = getelementptr [5 x i64], ptr @h_aligns, i64 0, i64 %j
  %align = load i64, ptr %ap
  call void @h_one(i64 %size, i64 %align)
  %j2 = add i64 %j, 1
  br label %iloop
inner_done:
  %i2 = add i64 %i, 1
  br label %outer
tail:
  call void @h_realloc()
  call void @h_reuse()
  call void @h_thread()
  %end = call i64 @salivo_get_active_allocations()
  %same = icmp eq i64 %end, %start
  br i1 %same, label %ok, label %bad
bad:
  call void @h_fail(i64 30, i64 %start, i64 %end)
  unreachable
ok:
  call i32 (ptr, ...) @printf(ptr @h_okfmt, i64 %end)
  call i32 @fflush(ptr null)
  ret void
}
