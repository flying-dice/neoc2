package main

import (
	"cmp"
	"fmt"
	"slices"
)

var items = func() []int {
	items, seed := make([]int, 100000), 1
	for i := range items {
		seed = (seed * 16807) % 2147483647
		items[i] = seed
	}
	return items
}()

func work() string {
	sorted := slices.Clone(items)
	slices.SortFunc(sorted, func(a, b int) int { return cmp.Compare(b, a) })
	sum := 0
	for i, item := range sorted {
		sum += item * (i % 10)
	}
	return fmt.Sprintf("%d %d %d", sorted[0], sorted[len(sorted)-1], sum)
}
