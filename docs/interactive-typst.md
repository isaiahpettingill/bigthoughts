# Interactive Typst (prototype)

In the topic document editor (Ctrl+Enter), paste a standalone fenced
`interactive-typst` block in Source mode. Return to the rendered view.
Use its sliders to change the drawing. **Edit visualization** opens the
original source; **Reset parameters** restores the declared defaults.

The opening lines declare numeric parameters:

    // slider name min max initial step

Names are ASCII identifiers, values are finite numbers, and each block supports
up to eight sliders. The rest of the block is ordinary Typst, with the existing
offline packages and document preamble. Sliders bind variables before the
document body. No new scripting runtime, network access or filesystem access
is added.

## Linear transformation and its determinant

````markdown
```interactive-typst
// slider a 0.25 4 2.25 0.25
// slider b 0.25 4 2 0.25
#import "@preview/cetz:0.3.2": canvas, draw
#let diagram(w, h) = canvas({
  import draw: *
  rect((0, 0), (4, 4), stroke: gray)
  for i in range(1, 4) {
    line((i, 0), (i, 4), stroke: 0.5pt + gray)
    line((0, i), (4, i), stroke: 0.5pt + gray)
  }
  rect((0, 0), (w, h), fill: rgb("#b5ded9"), stroke: rgb("#087e76"))
  content((w / 2, h / 2), [#(w * h)])
})
#grid(columns: (auto, auto), gutter: 12pt,
  [*Original* #linebreak() #diagram(1, 1)],
  [*Transformed* #linebreak() #diagram(a, b)],
)
$ J = mat(#a, 0; 0, #b), quad abs(det(J)) = #(a*b) $
```
````

## Function plot (polynomial)

````markdown
```interactive-typst
// slider a -2 2 1 0.1
#import "@preview/cetz:0.3.2": canvas
#import "@preview/cetz-plot:0.1.1": plot
#canvas({
  plot.plot(size: (7, 4), x-min: -3, x-max: 3, {
    plot.add(x => a * x * x, domain: (-3, 3))
  })
})
$ f(x) = #a x^2 $
```
````

## Algorithm steps

````markdown
```interactive-typst
// slider n 0 8 4 1
#{
  let a = 48
  let b = 18
  let rows = (([Step], [a], [b]),)
  for i in range(int(n) + 1) {
    rows.push((i, a, b))
    if b == 0 { break }
    let r = calc.rem(a, b)
    a = b
    b = r
  }
  table(columns: 3, ..rows.flatten())
}
```
````

## Scope

- Slider values are temporary view state, not edits to the map. Reopening the
  editor or changing the block source restores defaults.
- The canvas and visual exports use a static rendering of the default values.
  Markdown retains the fenced source. Interactive controls are currently only
  in standalone blocks in the topic document editor.
- The existing bounded drawing cache and worker render the previews; one
  pending request per block coalesces rapid slider changes. Compilation is not
  a hard real-time operation or a hard CPU-time sandbox.
- This is not a CAS. Dragging geometric points, symbolic differentiation,
  general statistical functions, and automatic execution tracing are future
  work. Typst functions and CeTZ plots are available now.
