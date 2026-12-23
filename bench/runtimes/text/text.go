package main

import (
	"fmt"
	"strconv"
	"strings"
)

func work() string {
	pieces := make([]string, 200000)
	for i := range pieces {
		pieces[i] = "item" + strconv.Itoa(i+1)
	}
	text := strings.Join(pieces, ",")
	back := strings.Split(text, ",")
	total := 0
	for _, piece := range back {
		total += len(piece)
	}
	return fmt.Sprintf("%d %d %d", len(text), len(back), total)
}
