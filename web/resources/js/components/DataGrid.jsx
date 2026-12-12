import { AgGridReact } from 'ag-grid-react';
import {
    CellStyleModule,
    ClientSideRowModelModule,
    ModuleRegistry,
    NumberFilterModule,
    RowApiModule,
    RowSelectionModule,
    RowStyleModule,
    TextFilterModule,
    TooltipModule,
    ValidationModule,
    themeQuartz,
} from 'ag-grid-community';

// Only the grid features the report uses, to keep the download small.
// ValidationModule explains misconfigurations in the console during
// development and is dropped from production builds.
ModuleRegistry.registerModules([
    ClientSideRowModelModule,
    TextFilterModule,
    NumberFilterModule,
    RowSelectionModule,
    RowApiModule,
    RowStyleModule,
    CellStyleModule,
    TooltipModule,
    ...(import.meta.env.DEV ? [ValidationModule] : []),
]);

// AG Grid in the Lab Results colours: white rows, hairline borders, teal for
// the selected row and focus.
export const labTheme = themeQuartz.withParams({
    fontFamily: '"IBM Plex Sans", system-ui, sans-serif',
    fontSize: 13,
    foregroundColor: 'var(--foreground)' ,
    backgroundColor: 'var(--card)' ,
    headerBackgroundColor: 'var(--muted)' ,
    headerTextColor: 'var(--muted-foreground)' ,
    headerFontWeight: 600,
    headerFontSize: 12,
    borderColor: 'var(--hairline)' ,
    rowBorder: { color: 'var(--hairline)' },
    wrapperBorderRadius: 6,
    accentColor: 'var(--primary)' ,
    selectedRowBackgroundColor: 'var(--accent)' ,
    rowHoverColor: 'var(--muted)' ,
    spacing: 6,
    rowHeight: 40,
    headerHeight: 36,
});

export default function DataGrid({ height = 360, className, ...props }) {
    return (
        <div className={className} style={{ height }}>
            <AgGridReact
                theme={labTheme}
                animateRows={false}
                suppressCellFocus={false}
                enableCellTextSelection
                ensureDomOrder
                defaultColDef={{ sortable: true, resizable: true, filter: true, minWidth: 80 }}
                {...props}
            />
        </div>
    );
}
