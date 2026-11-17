## MODIFIED Requirements

### Requirement: The Layout Primitive
`/prism/compose/ui` MUST declare `Layout(content: compose () -> Unit, modifier: Modifier = Modifier, measurePolicy: &MeasureScope.(List<Measurable>, Constraints) -> MeasureResult)`. A call MUST make one node of kind `layout`, whose children are those `content` composes, and whose content is measured by calling `measurePolicy` with the node's children as measurables, in order, and the constraints left by its modifier chain.

#### Scenario: A custom layout places its children diagonally
- **WHEN** a headless app of 400 × 300 composes `Diagonal { Text("a"); Text("bb") }`, where `compose fun Diagonal(content: compose () -> Unit) { Layout(content = content) { measurables, constraints -> val placeables = measurables.map { it.measure(constraints) }; var width = 0; var height = 0; for (p in placeables) { width += p.width; height += p.height }; layout(width, height) { var x = 0; var y = 0; for (p in placeables) { p.place(x, y); x += p.width; y += p.height } } } }`, runs under `--check-allocations`, and its script is `dump`
- **THEN** stdout is the lines `window 400x300`, `  layout #1 0,0 24x40`, `    text #2 0,0 8x20 "a"` and `    text #3 8,20 16x20 "bb"`, and the exit status is 0

#### Scenario: A grid of two columns
- **WHEN** a headless app of 400 × 300 composes `Grid(columns = 2) { Text("a"); Text("b"); Text("c") }`, where `Grid`'s policy measures each child with `Constraints(0, constraints.maxWidth / columns, 0, constraints.maxHeight)`, places child `i` at column `i % columns` of that width and below the rows before it, and takes the maximum width and the rows' total height, and its script is `dump`
- **THEN** stdout is the lines `window 400x300`, `  layout #1 0,0 400x40`, `    text #2 0,0 8x20 "a"`, `    text #3 200,0 8x20 "b"` and `    text #4 0,20 8x20 "c"`

## ADDED Requirements

### Requirement: Measurables and Placeables Are Their Nodes' Objects
`Measurable` MUST be an interface and `Placeable` an abstract class, as Compose's, implemented by one object per node and per layout step of its chain, made when the node is created or its chain set and kept by the node; `measure` MUST return that object with its new size. A policy's list MUST be its node's ("A Node Keeps Its Children's List"), so that a layout pass allocates nothing.

#### Scenario: Resizing lays out without allocating
- **WHEN** `examples/apps/todo/large.prism` runs headless with the script `frame`, then `resize 801 600`, `frame`, `resize 800 600`, `frame`, under `--frame-stats`
- **THEN** the frames after the first allocate nothing, and the layouts match those of the same script before this change

#### Scenario: Nodes keep their measurables while their chains change
- **WHEN** a text whose chain holds no step, then one, two and three paddings and none again, on each of thirty clicks, runs headless under `--check-allocations`
- **THEN** it lays out as the chain says on every pass and passes the allocation check, the node functions making an object only for a position its node lacks (four for the text), and a measurable given for any other position, or that is no object, ends the program as a misuse rather than leaving the position to be filled again

#### Scenario: A policy that keeps its list
- **WHEN** a measure policy stores its `measurables` in a remembered `MutableList` holder and a later frame lays the node out again
- **THEN** the kept list still holds the measurables it was given, unchanged by the later pass, and the program passes `--check-allocations`

### Requirement: A Node Keeps Its Children's List
The list of its children's measurables a node's policy is lent MUST be kept by the node and filled again only when its children changed since, as Compose's `childDelegates`: a pass that changes no children fills no list. A list the policy kept is let go by the node, which is lent a new one next.

#### Scenario: Children that change between passes are lent as they are
- **WHEN** a `Row` and a `Layout` whose policy places its children side by side each hold a keyed text per item of a state list, and clicks add an item, remove the first, swap the first and the last, then clear the list, the script dumping after each, headless under `--check-allocations`
- **THEN** each dump lays out exactly the items of that moment in their order, in both layouts, and the program passes the allocation check

### Requirement: The Toolkit's Layouts Are Lent Their Children's Objects
The toolkit's own layouts (`Box`, `Row`, `Column`, `Surface`, `Spacer`) MUST register their policies as lent their children's own `NodeMeasurable` objects (`&List<NodeMeasurable>`), which they read with no cast. Such a policy MUST never be called with a child that lacks its object: its measurement reports an error, as a raising policy's does.

#### Scenario: The toolkit's layouts read their children without a cast
- **WHEN** a column of rows of boxes, texts and spacers, with paddings and weights, is laid out headless at two widths under `--check-allocations`
- **THEN** it lays out and draws as before, and no toolkit policy's body holds a cast or a type test of a measurable
