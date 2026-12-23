package main

import "fmt"

func work() string {
	x, sum := 0.5, 0.0
	for range 5000000 {
		x = 3.75 * x * (1.0 - x)
		sum += x / (1.0 + x)
	}
	return fmt.Sprintf("%.9f %.9f", sum, x)
}
