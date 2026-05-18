# Description
A terminal application that allows the modification of a sqlite database interactively.

# Stack
- Rust 1.95
- ratatui
- a sqlite database crate
- clap command line option crate

# Operation
Command line takes an existing sqlite database file.

App has a dropdown for selecting the table to modify.
The app has field selectors: a pair of field name (taken from the table) and a selector value to narrow the search. The UI shows every column of the selected table with an entry field to provide a [partial] value for the field.
- if the field is a string, the match is partial
- if the field is an integer, the match is exact.

The application shows every row that matches the field selectors. If the field selector has no selector value, all rows match on that field selector. If the field selector has a value, the rows are reduced to only those that match that field value (and all other valeus). On every key press inside a selector value, a SQL query is run like:
```
SELECT *
FROM <TABLE>
WHERE 1=1 
AND <column> = <selector-value> // if there is a selector-value; else, omit this selection
```

The user may edit the values shown in the rows' fields, and those changed values are persisted to the database when the user selects the UI `Save` button. The application runs a SQL UPDATE command against each dirty row and sets it back to being a clean row.

The user may clear value changes by selecting the UI `Clear` button.

The application keeps track of the currently dirty rows (rows that have at least one change to a field made by the user). If the user presses `Clear`, all the rows become clean again.

The display at the bottom shows:
- how many rows are currently selected/shown
- how many rows are dirty

# Transitions
If the user changes the table selection while there are unsaved dirty rows, the application prompts the user for a decision to save before changing the table.

# UI Display
There is an upper horizontal section for the table selector.
There is a horizontal area below this for the field selectors for that table.
There is a grid of database rows, with values appearing in the same order as field selectors above.
There is a row of buttons for handling of the current dirty rows: Save, Clear, and Exit (to exit the application).

The UI may be stretched/resized. No space is ever taken from the non-grid areas.
If the UI becomes larger, the space is given to the grid.
If the UI becomes smaller, the space is taken from the grid.
If the UI cannot show all the field selectors in a single row, then the UI has a horizontal scroll bar.

To make the use of the field selectors easier, they may be re-ordered:
- a field selector can be focused with a click.
- field selectors can be traversed left-right from the focused selector using the left and right arrow keys
- the focused field selector can be moved left and right with the Ctrl-Left and Ctrl-Right key combinations
If a column is moved, then the ordering affects the order of fields in the grid, too, and the display updates accordingly.  
