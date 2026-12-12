<!doctype html>
<html lang="en">
<head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <meta name="robots" content="noindex, nofollow">
    <meta name="csrf-token" content="{{ csrf_token() }}">
    <title>{{ isset($title) ? $title.' · ' : '' }}SEO Check</title>
    @vite(['resources/css/app.css', 'resources/js/app.js'])
</head>
<body>
    <header class="topbar">
        <div class="topbar-in">
            <a href="{{ route('home') }}" class="brand">
                <svg class="brand-mark" viewBox="0 0 24 24" fill="none" aria-hidden="true">
                    <rect x="1" y="1" width="22" height="22" rx="6" fill="#0c6650"/>
                    <path d="M6 15.5l3.2-3.4 2.9 2.4L18 8" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
                </svg>
                SEO Check
            </a>
            <nav><a href="{{ route('home') }}#recent">Recent checks</a></nav>
        </div>
    </header>
    <main class="page @yield('page-class')">
        @yield('content')
    </main>
</body>
</html>
