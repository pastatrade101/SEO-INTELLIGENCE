import { useEffect, useRef } from 'react';
import * as echarts from 'echarts/core';
import { BarChart, LineChart } from 'echarts/charts';
import { GridComponent, LegendComponent, MarkAreaComponent, MarkLineComponent, TooltipComponent } from 'echarts/components';
import { SVGRenderer } from 'echarts/renderers';

echarts.use([BarChart, LineChart, GridComponent, LegendComponent, MarkAreaComponent, MarkLineComponent, TooltipComponent, SVGRenderer]);

export const chartFont = { fontFamily: '"IBM Plex Sans", system-ui, sans-serif', color: '#56636f', fontSize: 12 };

/**
 * A small ECharts wrapper: builds the chart once, swaps the option when it
 * changes and follows the container's size. SVG output keeps it crisp in
 * print.
 */
export default function EChart({ option, height = 220, className, label }) {
    const ref = useRef(null);
    const chart = useRef(null);

    useEffect(() => {
        chart.current = echarts.init(ref.current, null, { renderer: 'svg' });
        const ro = new ResizeObserver(() => chart.current?.resize());
        ro.observe(ref.current);
        return () => {
            ro.disconnect();
            chart.current?.dispose();
            chart.current = null;
        };
    }, []);

    useEffect(() => {
        chart.current?.setOption({ textStyle: chartFont, animation: !window.matchMedia('(prefers-reduced-motion: reduce)').matches, ...option }, true);
    }, [option]);

    return <div ref={ref} role="img" aria-label={label} className={className} style={{ height, width: '100%' }} />;
}
