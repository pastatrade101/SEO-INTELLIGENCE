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
    foregroundColor: '#16202a',
    backgroundColor: '#ffffff',
    headerBackgroundColor: '#f4f6f8',
    headerTextColor: '#56636f',
    headerFontWeight: 600,
    headerFontSize: 12,
    borderColor: '#e4e7eb',
    rowBorder: { color: '#e4e7eb' },
    wrapperBorderRadius: 6,
    accentColor: '#0f5f58',
    selectedRowBackgroundColor: '#e3f3ef',
    rowHoverColor: '#f4f6f8',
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
