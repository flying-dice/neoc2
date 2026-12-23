package main

import "fmt"

type Point struct{ x, y int }

func (p *Point) norm() int {
	return p.x*p.x + p.y*p.y
}

func work() string {
	keep, total := make([]*Point, 10000), 0
	for i := range 300000 {
		point := &Point{i % 100, i % 7}
		keep[i%10000] = point
		total += point.norm()
	}
	return fmt.Sprintf("%d %d", total, keep[9999].norm())
}
