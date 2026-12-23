package main

import (
	"fmt"
	"strconv"
)

var words = func() []string {
	words, seed := make([]string, 500000), 1
	for i := range words {
		seed = (seed*171 + 11213) % 53125
		words[i] = "w" + strconv.Itoa(seed%5000)
	}
	return words
}()

func work() string {
	counts := map[string]int{}
	for _, word := range words {
		counts[word]++
	}
	most := 0
	for _, count := range counts {
		most = max(most, count)
	}
	return fmt.Sprintf("%d %d %d", len(counts), most, counts["w7"])
}
