# TODO

Temporary changes to undo, and why.

## To fix

- **A DXF whose header says inches is read several times over.** Each render or import
  loads and parses it about four times: `template::geom::units_doubt` reads it and works
  out its frame, and `dxf_frame` loads it again and calls `units_guess`, which does it
  all once more. Work the doubt out once and pass it to `dxf_frame`.
