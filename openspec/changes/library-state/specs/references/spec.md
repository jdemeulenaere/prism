## REMOVED Requirements

### Requirement: Values Written Into a State Escape
**Reason**: A state's setter is a library function whose parameter is an ordinary by-value `T`, and type arguments hold no borrows, so the general rules already reject a value holding a borrow.
**Migration**: None.
