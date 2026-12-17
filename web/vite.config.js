import { defineConfig } from 'vite';
import laravel from 'laravel-vite-plugin';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';
import { fileURLToPath, URL } from 'node:url';

export default defineConfig({
    plugins: [
        laravel({
            input: ['resources/css/app.css', 'resources/js/app.jsx'],
            refresh: true,
        }),
        react(),
        tailwindcss(),
    ],
    resolve: {
        alias: {
            '@': fileURLToPath(new URL('./resources/js', import.meta.url)),
        },
    },
    build: {
        rolldownOptions: {
            output: {
                // The two large libraries get their own cached files, loaded only by pages that
                // show a grid or a chart. React gets its own file first (higher priority): a group
                // also takes in the modules its library uses, and with React inside ag-grid's file
                // every page loaded the grid (about 1 MB) before it could show anything.
                codeSplitting: {
                    groups: [
                        { name: 'react', test: /node_modules[\\/](react|react-dom|scheduler)[\\/]/, priority: 2 },
                        { name: 'echarts', test: /node_modules[\\/](echarts|zrender)[\\/]/, priority: 1 },
                        { name: 'ag-grid', test: /node_modules[\\/]ag-grid/, priority: 1 },
                    ],
                },
            },
        },
    },
    server: {
        watch: {
            ignored: ['**/storage/framework/views/**'],
        },
    },
});
