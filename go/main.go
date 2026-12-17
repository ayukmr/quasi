package main

// #include <stdlib.h>
import "C"

import (
	"unsafe"
	"charm.land/glamour/v2"
)

//export glamour_render
func glamour_render(md *C.char, style *C.char, width C.int) *C.char {
	r, err := glamour.NewTermRenderer(
		glamour.WithStylePath(C.GoString(style)),
		glamour.WithWordWrap(int(width)),
	)
	if err != nil {
		return nil
	}

	s, err := r.Render(C.GoString(md))
	if err != nil {
		return nil
	}

	return C.CString(s)
}

//export glamour_free
func glamour_free(p *C.char) {
	if p != nil {
		C.free(unsafe.Pointer(p))
	}
}

func main() {}
