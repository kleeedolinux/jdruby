// Go control for latency.rb. The same logical graph, mutations and checksums
// exercise a different allocator and object layout. LIVE_MB scales the input,
// it does not guarantee equal resident or live bytes in the two runtimes.
// Run with Go 1.22+ and compare the upper bound of the GC pause histogram.
package main

import (
	"fmt"
	"os"
	"runtime"
	"runtime/metrics"
	"sort"
	"strconv"
	"strings"
	"time"
)

type node struct {
	next    *node
	payload map[string]any
	id      int
}

func option(name string, fallback int) int {
	if s := os.Getenv(name); s != "" {
		n, err := strconv.Atoi(s)
		if err != nil || n < 1 {
			panic("invalid " + name)
		}
		return n
	}
	return fallback
}

func pauses() {
	s := []metrics.Sample{{Name: "/sched/pauses/total/gc:seconds"}}
	metrics.Read(s)
	h := s[0].Value.Float64Histogram()
	var count, seen uint64
	for _, n := range h.Counts {
		count += n
	}
	if count == 0 {
		panic("no GC pauses")
	}
	fmt.Printf("Go GC pauses n=%d", count)
	q := []uint64{50, 99, 100}
	for i, n := range h.Counts {
		seen += n
		for len(q) > 0 && seen*100 >= q[0]*count {
			fmt.Printf(" p%d<%.6fms", q[0], h.Buckets[i+1]*1000)
			q = q[1:]
		}
	}
	fmt.Println()
}

// Keep each short-lived tuple on the heap to model Ruby array allocation.
var tmp []any

func main() {
	units := option("LIVE_MB", 500) * 1640
	iters := option("ITERS", 4000)
	seed := 12345
	rnd := func() int {
		seed = (seed*1103515245 + 12345) & 0x7fffffff
		return seed
	}
	var head *node
	var chunks [][]*node
	start := time.Now()
	for i := 0; i < units; {
		var chunk []*node
		for len(chunk) < 64 && i < units {
			s := strings.Repeat("str"+strconv.Itoa(i)+"-", 6)
			a := []any{i, i + 1, []any{i, s}, []any{i * 2}}
			h := map[string]any{"id": i, "name": s, "list": a}
			head = &node{head, h, i}
			chunk = append(chunk, head)
			i++
		}
		chunks = append(chunks, chunk)
	}
	build := time.Since(start)
	ring := make([]map[string]any, 4096)
	times := make([]time.Duration, iters)
	checksum, walk := 0, 0
	start = time.Now()
	for k := 0; k < iters; k++ {
		t := time.Now()
		for m := 0; m < 200; m++ {
			tmp = []any{m, m + 1, "t" + strconv.Itoa(m)}
			checksum = (checksum + tmp[0].(int) + len(tmp[2].(string))) & 0xffffff
		}
		for r := 0; r < 20; r++ {
			ring[rnd()%len(ring)] = map[string]any{"k": k, "v": strconv.Itoa(k) + "," + strconv.Itoa(r)}
		}
		for r := 0; r < 10; r++ {
			c := chunks[rnd()%len(chunks)]
			n := c[rnd()%len(c)]
			n.payload["list"].([]any)[3] = []any{k, r}
			n.payload["extra"] = "m" + strconv.Itoa(k)
			checksum = (checksum + n.id) & 0xffffff
		}
		times[k] = time.Since(t)
	}
	total := time.Since(start)
	for n := head; n != nil; n = n.next {
		walk = (walk + n.payload["list"].([]any)[0].(int) + len(n.payload["name"].(string))) & 0xffffff
	}
	sort.Slice(times, func(i, j int) bool { return times[i] < times[j] })
	fmt.Printf("units=%d build_s=%.3f iters=%d loop_s=%.3f\n", units, build.Seconds(), iters, total.Seconds())
	fmt.Printf("iter_ms p50=%.3f p99=%.3f max=%.3f\n", times[iters/2].Seconds()*1000, times[iters*99/100].Seconds()*1000, times[iters-1].Seconds()*1000)
	fmt.Printf("checksum=%d walk=%d\n", checksum, walk)
	pauses()
	runtime.KeepAlive(chunks)
	runtime.KeepAlive(ring)
}
