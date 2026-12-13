import { useEffect, useRef, useState } from 'react';
import * as echarts from 'echarts/core';
import { BarChart, LineChart } from 'echarts/charts';
import { GridComponent, LegendComponent, MarkAreaComponent, MarkLineComponent, TooltipComponent } from 'echarts/components';
import { SVGRenderer } from 'echarts/renderers';
import { severityColor } from '@/components/Severity';

echarts.use([BarChart, LineChart, GridComponent, LegendComponent, MarkAreaComponent, MarkLineComponent, TooltipComponent, SVGRenderer]);

export const chartFont = { fontFamily: '"IBM Plex Sans", system-ui, sans-serif', color: '#56636f', fontSize: 12 };

/** Chart colours from the current theme (light or pure-black dark). */
export function chartColors() {
    const css = getComputedStyle(document.documentElement);
    const v = (name, fallback) => css.getPropertyValue(name).trim() || fallback;
    const dark = document.documentElement.dataset.theme === 'dark';
    return {
        dark,
        text: v('--muted-foreground', '#56636f'),
        strong: v('--foreground', '#16202a'),
        axis: v('--border', '#d5dbe1'),
        split: v('--hairline', '#e4e7eb'),
        bar: dark ? '#ffa53d' : '#0f5f58',
        barAlt: dark ? '#8fb6ff' : '#2b4a75',
        sev: dark
            ? Object.fromEntries(Object.keys(severityColor).map((k) => [k, v(`--sev-${k}`, severityColor[k])]))
            : severityColor,
        tooltip: dark ? { backgroundColor: '#111', borderColor: '#2e2e2e', textStyle: { color: '#f5f5f5' } } : {},
    };
}

/**
 * A small ECharts wrapper: builds the chart once, swaps the option when it
 * changes and follows the container's size. SVG output keeps it crisp in
 * print. `option` may be a function of chartColors(); it is built again when
 * the theme changes.
 */
export default function EChart({ option, height = 220, className, label }) {
    const ref = useRef(null);
    const chart = useRef(null);
    const [colors, setColors] = useState(chartColors);

    useEffect(() => {
        const watch = new MutationObserver(() => setColors(chartColors()));
        watch.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
        return () => watch.disconnect();
    }, []);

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
        const built = typeof option === 'function' ? option(colors) : option;
        const tooltip = built.tooltip ? { tooltip: { ...colors.tooltip, ...built.tooltip } } : {};
        chart.current?.setOption({
            textStyle: { ...chartFont, color: colors.text },
            animation: !window.matchMedia('(prefers-reduced-motion: reduce)').matches,
            ...built,
            ...tooltip,
        }, true);
    }, [option, colors]);

    return <div ref={ref} role="img" aria-label={label} className={className} style={{ height, width: '100%' }} />;
}
