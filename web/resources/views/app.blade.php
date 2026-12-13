<!doctype html>
<html lang="en">
<head>
    <meta charset="utf-8">
    <link rel="icon" type="image/svg+xml" href="/favicon.svg">
    <link rel="alternate icon" href="/favicon.ico">
    <link rel="apple-touch-icon" href="/apple-touch-icon.png">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <meta name="robots" content="noindex, nofollow">
    <script>
        try {
            const preference = localStorage.getItem('seo-check-theme');
            document.documentElement.dataset.theme = preference === 'dark' || (preference !== 'light' && window.matchMedia('(prefers-color-scheme: dark)').matches) ? 'dark' : 'light';
            if (localStorage.getItem('seo-check-sidebar') === 'collapsed') document.documentElement.dataset.sidebar = 'collapsed';
        } catch {
            document.documentElement.dataset.theme = 'light';
        }
    </script>
    <meta name="csrf-token" content="{{ csrf_token() }}">
    <title inertia>SEO Check</title>
    @viteReactRefresh
    @vite(['resources/css/app.css', 'resources/js/app.jsx'])
    @inertiaHead
</head>
<body>
    @inertia
</body>
</html>
