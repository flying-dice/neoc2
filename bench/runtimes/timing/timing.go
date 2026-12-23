package main

import (
	"fmt"
	"os"
	"slices"
	"time"
)

func main() {
	var times []int64
	var result string
	for r := range @REPEATS@ {
		begin := time.Now()
		value := work()
		times = append(times, time.Since(begin).Nanoseconds())
		if r > 0 && value != result {
			panic("result changed")
		}
		result = value
	}
	fmt.Println(result)
	later := times[len(times)/2:]
	slices.Sort(later)
	fmt.Fprintln(os.Stderr, "ns", (later[(len(later)-1)/2]+later[len(later)/2])/2)
}
