## ADDED Requirements

### Requirement: Static Property Objects
For each delegated declaration, the code unit MUST emit one static object whose header holds `STATIC_COUNT_WORD` and the runtime's `KProperty` descriptor (`SingleInterfaceDescriptor` with `KPROPERTY_INTERFACE_ID` and a one-slot interface table for `name`) and whose contents hold the pointer to the static string literal of the property's name. Passing the `property` argument MUST load that static address without heap allocation, even when the file does not import `/prism/core/k_property`.

#### Scenario: Passing a delegated property allocates nothing
- **WHEN** a program delegates to a delegate that reads `property.name`, checks `property is KProperty<*>` and stores `property` in a local `Any`, and runs with `--check-allocations` and an allocation counter
- **THEN** `property.name` returns the property's name, `property is KProperty<*>` is `true`, and passing `property` makes zero heap allocations
