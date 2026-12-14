{{--
    Monthly client report: five A4 pages (six when form checks need a page
    of their own). The same page is the PDF (dompdf,
    $pdf = true) and the admin preview in a browser. dompdf reads CSS 2.1
    with some CSS 3, so the layout uses tables and fixed sizes, not flex or
    grid. Everything printed is escaped with {{ }}; the two charts are SVGs
    built from numbers only.
--}}
@php
    $brand = $v->brand();
    $contact = $v->contact();
    $accent = $brand['accent'];
    $m = $v->m;
    $tiles = $v->tiles();
    $seo = $m['seo'] ?? null;
    $incidents = $v->incidentRows();
    // Page 2 has room for five: outages first, then the longest, shown in time order.
    $shownIncidents = collect($incidents)->sortByDesc(fn ($i) => [$i['outage'], $i['minutes']])->take(5)->sortBy('sort')->values()->all();
    $renewals = $v->renewalRows();
    $watched = $v->watchedRows();
    $forms = $v->formRows();
    $chart = $v->responseChart();
    $trend = $v->trendChart();
    // Form checks share page 3 unless they would push it over: then they get page 4.
    $formsPage = $v->formsOwnPage();
    $pages = $formsPage ? 6 : 5;
    $after = $formsPage ? 1 : 0;
    $font = fn (string $file) => $pdf ? public_path('fonts/report/'.$file) : asset('fonts/report/'.$file);
    $img = fn (?string $svg) => $svg ? 'data:image/svg+xml;base64,'.base64_encode($svg) : null;
    $title = $v->domain().' · '.$v->monthLabel();
@endphp
<!doctype html>
<html lang="en">
<head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>{{ $title }}</title>
    <style>
        @font-face { font-family: 'Plex'; src: url('{{ $font('IBMPlexSans-Regular.ttf') }}') format('truetype'); font-weight: 400; font-style: normal; }
        @font-face { font-family: 'Plex'; src: url('{{ $font('IBMPlexSans-SemiBold.ttf') }}') format('truetype'); font-weight: 600; font-style: normal; }
        @page { margin: 0; }
        html, body { margin: 0; padding: 0; }
        body { font-family: 'Plex', Helvetica, Arial, sans-serif; font-size: 9.5pt; line-height: 1.45; color: #1d2026; }
        .page { position: relative; width: 178mm; height: 264mm; padding: 16mm 16mm 15mm; page-break-after: always; overflow: hidden; background: #fff; }
        .page.last { page-break-after: auto; }
        h1, h2, h3, p { margin: 0; }
        b, strong, h1, h2, h3, th { font-weight: 600; }
        table { border-collapse: collapse; }

        .top { width: 100%; }
        .top td { vertical-align: middle; padding: 0; }
        .brand { font-size: 10.5pt; font-weight: 600; color: #12151b; }
        .brand-dot { display: inline-block; width: 9px; height: 9px; background: {{ $accent }}; margin-right: 6px; }
        .doc { text-align: right; font-size: 8pt; letter-spacing: .08em; text-transform: uppercase; color: #7a7d83; }
        .rule { height: 1px; background: #e6e2da; margin: 9px 0 0; }

        .kicker { margin-top: 15mm; font-size: 8pt; letter-spacing: .1em; text-transform: uppercase; font-weight: 600; color: {{ $accent }}; }
        h1 { margin-top: 3mm; font-size: 25pt; line-height: 1.15; color: #12151b; }
        .for { margin-top: 2.5mm; font-size: 10pt; color: #5a5d63; }
        .lede { margin-top: 10mm; font-size: 14pt; line-height: 1.5; color: #12151b; }

        .tiles { width: 100%; margin-top: 11mm; }
        .tiles td { width: 25%; vertical-align: top; padding: 0 2.2mm 0 0; }
        .tiles td.lastcol { padding-right: 0; }
        .tile { background: #f6f3ee; padding: 4mm 3.5mm 3.5mm; height: 27mm; }
        .tile-label { font-size: 7.5pt; letter-spacing: .08em; text-transform: uppercase; color: #7a7d83; font-weight: 600; }
        .tile-value { margin-top: 2mm; font-size: 20pt; line-height: 1.1; font-weight: 600; color: #12151b; }
        .tile-unit { font-size: 10pt; color: #7a7d83; font-weight: 400; }
        .tile-note { margin-top: 1.5mm; font-size: 8pt; line-height: 1.35; color: #5a5d63; }

        .section { margin-top: 9mm; }
        h2 { font-size: 15pt; color: #12151b; }
        h3 { font-size: 10.5pt; color: #12151b; margin-top: 7mm; }
        .sub { margin-top: 1.5mm; font-size: 9pt; color: #5a5d63; }
        .muted { color: #7a7d83; }
        .small { font-size: 8pt; line-height: 1.4; }

        .list { width: 100%; margin-top: 3mm; }
        .list th { text-align: left; font-size: 7.5pt; letter-spacing: .06em; text-transform: uppercase; color: #7a7d83; padding: 0 3mm 2mm 0; border-bottom: 1px solid #d9d4ca; }
        .list td { padding: 2mm 3mm 2mm 0; border-bottom: 1px solid #eeeae3; vertical-align: top; }
        .list .num { white-space: nowrap; }
        /* Page 3 with form checks: tighter, so renewals, forms and checks stay on one page. */
        .tight .section { margin-top: 6mm; }
        .tight .list td { padding: 1.4mm 3mm 1.4mm 0; }

        .cal { margin: 2mm 0 0 -1.4mm; border-collapse: separate; border-spacing: 1.4mm; }
        .cal th { width: 12mm; font-size: 7.5pt; color: #7a7d83; font-weight: 600; text-align: center; padding: 0; }
        .cal td { width: 12mm; height: 8.5mm; padding: 0; text-align: center; vertical-align: middle; font-size: 8pt; font-weight: 600; color: #fff; }
        .cal td.blank { background: none; }
        .t-good { background: #3a9d6e; } .t-fair { background: #8cc7a2; } .t-warn { background: #e9a83a; } .t-bad { background: #d9534a; }
        .cal td.t-none { background: #f1efea; color: #a3a5aa; font-weight: 400; }
        .legend { margin-top: 2.5mm; font-size: 7.5pt; color: #5a5d63; }
        .sw { display: inline-block; width: 8px; height: 8px; margin: 0 3px 0 9px; }

        .pill { font-size: 8pt; font-weight: 600; padding: 0.6mm 2mm; }
        .p-good { color: #24724f; background: #e3f2ea; } .p-fair { color: #3b6f4f; background: #edf6f0; }
        .p-warn { color: #8a5a00; background: #fbefd6; } .p-bad { color: #a13a33; background: #fbe4e2; } .p-none { color: #6b6e74; background: #f1efea; }

        .score { font-size: 38pt; line-height: 1; font-weight: 600; color: #12151b; }
        .score small { font-size: 13pt; color: #7a7d83; font-weight: 400; }
        .fix { margin-top: 2.5mm; padding: 2.8mm 4mm; background: #f6f3ee; }
        .fix-title { font-size: 10pt; font-weight: 600; color: #12151b; }
        .note-box { margin-top: 3mm; padding: 4mm 4.5mm; background: #f6f3ee; font-size: 10pt; line-height: 1.55; min-height: 20mm; }
        .contact { width: 100%; margin-top: 3mm; }
        .contact td { padding: 1.6mm 4mm 1.6mm 0; vertical-align: top; }

        .foot { position: absolute; left: 16mm; right: 16mm; bottom: 9mm; font-size: 7.5pt; color: #8a8c90; border-top: 1px solid #eeeae3; padding-top: 2mm; }
        .foot table { width: 100%; }
        .foot td { padding: 0; }

        @if (! $pdf)
            body { background: #e7e4dd; padding: 24px 0; }
            .page { margin: 0 auto 24px; box-shadow: 0 1px 2px rgba(18,21,27,.08), 0 12px 32px rgba(18,21,27,.10); }
            .tile, .page { box-sizing: content-box; }
        @endif
    </style>
</head>
<body>

{{-- Page 1: summary --}}
<div class="page">
    @include('reports.partials.top')
    <p class="kicker">Website care report · {{ $v->monthLabel() }}</p>
    <h1>{{ $v->domain() }}</h1>
    <p class="for">Prepared for {{ $m['client']['name'] }}@if ($m['plan']) · {{ $m['plan'] }}@endif · {{ $v->periodText() }}</p>
    <p class="lede">{{ $v->summary() }}</p>

    <table class="tiles"><tr>
        @foreach ($tiles as $i => $t)
            <td class="{{ $i === 3 ? 'lastcol' : '' }}"><div class="tile">
                <div class="tile-label">{{ $t['label'] }}</div>
                <div class="tile-value">{{ $t['value'] }}@if ($t['unit'])<span class="tile-unit">{{ $t['unit'] }}</span>@endif</div>
                <div class="tile-note">{{ $t['note'] }}</div>
            </div></td>
        @endforeach
    </tr></table>

    <div class="section">
        <h3 style="margin-top:0">In this report</h3>
        <table class="list">
            <tr><td style="width:10mm" class="muted">2</td><td><b>Availability.</b> Day by day uptime, response times and every incident.</td></tr>
            <tr><td class="muted">3</td><td><b>Renewals and checks.</b> Domain, certificate and hosting dates, and what we watch.</td></tr>
            <tr><td class="muted">4</td><td><b>Search health.</b> Your SEO Health score, what was fixed and what to fix next.</td></tr>
            <tr><td class="muted">5</td><td><b>Work done and next steps.</b> What we did this month and what comes next.</td></tr>
        </table>
    </div>
    @include('reports.partials.foot', ['n' => 1])
</div>

{{-- Page 2: availability --}}
<div class="page">
    @include('reports.partials.top')
    <div class="section" style="margin-top:8mm">
        <h2>Availability</h2>
        <p class="sub">Each square is one day of {{ $v->monthName() }}, coloured by how much of the day the website answered.</p>
        @php $cal = $v->calendar(); @endphp
        @if ($cal)
            <table class="cal">
                <tr>@foreach (['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'] as $dn)<th>{{ $dn }}</th>@endforeach</tr>
                @foreach ($cal as $week)
                    <tr>
                        @foreach ($week as $cell)
                            @if ($cell)<td class="t-{{ $cell['tone'] }}">{{ $cell['day'] }}</td>@else<td class="blank"></td>@endif
                        @endforeach
                    </tr>
                @endforeach
            </table>
            <p class="legend"><span class="sw t-good" style="margin-left:0"></span>100%<span class="sw t-fair"></span>99% or more<span class="sw t-warn"></span>95% or more<span class="sw t-bad"></span>Less than 95%<span class="sw" style="background:#f1efea"></span>Not checked</p>
        @endif
    </div>

    <div class="section" style="margin-top:7mm">
        <h3 style="margin-top:0">Response time</h3>
        <p class="sub">How long the home page took to answer each day. Solid line: typical time. Dashed line: the slowest 5% of checks.</p>
        @if ($chart)
            <img src="{{ $img($chart) }}" alt="" style="width:170mm;height:46mm;margin-top:3mm">
        @else
            <p class="sub muted">No response times yet.</p>
        @endif
    </div>

    <div class="section" style="margin-top:6mm">
        <h3 style="margin-top:0">Incidents</h3>
        @if ($incidents)
            <table class="list">
                <tr><th style="width:27mm">When</th><th style="width:25mm">How long</th><th>What happened</th><th style="width:52mm">What was done</th></tr>
                @foreach ($shownIncidents as $i)
                    <tr>
                        <td class="num">{{ $i['when'] }}</td>
                        <td class="num">{{ $i['duration'] }}</td>
                        <td>@if ($i['outage'])<b>{{ $i['what'] }}</b>@else{{ $i['what'] }}@endif</td>
                        <td>{{ $i['done'] }}</td>
                    </tr>
                @endforeach
            </table>
            @if (count($incidents) > count($shownIncidents))
                <p class="sub small">And {{ count($incidents) - count($shownIncidents) }} more, shorter ones.</p>
            @endif
        @else
            <p class="sub">No incidents this month. Every check found the website working.</p>
        @endif
    </div>
    @include('reports.partials.foot', ['n' => 2])
</div>

{{-- Page 3: renewals, form checks and what is watched --}}
<div class="page{{ $forms && ! $formsPage ? ' tight' : '' }}">
    @include('reports.partials.top')
    <div class="section" style="margin-top:8mm">
        <h2>Renewals</h2>
        <p class="sub">The dates that keep your website online. We remind you well before each one.</p>
        @if ($renewals)
            <table class="list" style="margin-top:4mm">
                <tr><th style="width:34mm">Item</th><th>Details</th><th style="width:28mm">Expires</th><th style="width:40mm">Status</th></tr>
                @foreach ($renewals as $row)
                    <tr>
                        <td><b>{{ $row['what'] }}</b></td>
                        <td>{{ $row['label'] }}@if ($row['provider'])<br><span class="muted small">{{ $row['provider'] }}</span>@endif</td>
                        <td class="num">{{ $row['date'] }}</td>
                        <td><span class="pill p-{{ $row['tone'] }}">{{ $row['status'] }}</span></td>
                    </tr>
                @endforeach
            </table>
        @else
            <p class="sub">No renewal dates on record yet.</p>
        @endif
    </div>

    @if ($forms && ! $formsPage)
        @include('reports.partials.forms')
    @endif

    <div class="section">
        <h2>What we watch</h2>
        <p class="sub">Checks that run day and night from our monitoring server.</p>
        <table class="list" style="margin-top:4mm">
            <tr><th style="width:44mm">Check</th><th>How</th><th style="width:30mm">Now</th></tr>
            @foreach ($watched as $w)
                <tr><td><b>{{ $w['what'] }}</b></td><td>{{ $w['how'] }}</td><td>{{ $w['state'] }}</td></tr>
            @endforeach
        </table>
    </div>
    @include('reports.partials.foot', ['n' => 3])
</div>

@if ($formsPage)
    {{-- Page 4 when there are many forms or failures: form checks --}}
    <div class="page">
        @include('reports.partials.top')
        @include('reports.partials.forms', ['first' => true])
        @include('reports.partials.foot', ['n' => 4])
    </div>
@endif

{{-- Page 4: search health --}}
<div class="page">
    @include('reports.partials.top')
    <div class="section" style="margin-top:8mm">
        <h2>Search health</h2>
        @if ($seo && $seo['score'] !== null)
            <p class="sub">A technical check of {{ number_format($seo['pages_checked']) }} {{ $seo['pages_checked'] === 1 ? 'page' : 'pages' }} on {{ $seo['crawled_at'] ? \Illuminate\Support\Carbon::parse($seo['crawled_at'])->setTimezone(\App\Services\Renewals::tz())->format('j F Y') : 'report day' }}.</p>
            <table style="width:100%;margin-top:5mm"><tr>
                <td style="width:60mm;vertical-align:top;padding:0">
                    <div class="tile-label">SEO Health score</div>
                    <div class="score" style="margin-top:2mm">{{ $seo['score'] }}<small>/100</small></div>
                    <p class="sub">{{ $seo['label'] }}@if (($seo['previous'] ?? null) !== null), {{ $seo['score'] - $seo['previous'] >= 0 ? '+' : '' }}{{ $seo['score'] - $seo['previous'] }} since last month @endif</p>
                </td>
                <td style="vertical-align:top;padding:0">
                    @if ($trend)
                        <div class="tile-label">Last months</div>
                        <img src="{{ $img($trend) }}" alt="" style="width:100mm;margin-top:2mm">
                    @endif
                </td>
            </tr></table>

            <h3>Fixed this month</h3>
            @if ($seo['fixed_count'] > 0)
                <p class="sub">{{ number_format($seo['fixed_count']) }} {{ $seo['fixed_count'] === 1 ? 'problem was' : 'problems were' }} no longer found compared with the check before{{ $seo['fixed'] ? ', including:' : '.' }}</p>
                @if ($seo['fixed'])
                    <p style="margin-top:2mm">@foreach (array_slice($seo['fixed'], 0, 5) as $f)<span class="sw t-good" style="margin:0 4px 0 {{ $loop->first ? '0' : '10px' }}"></span>{{ $f }}@endforeach</p>
                @endif
            @else
                <p class="sub">Nothing new to report{{ ($seo['previous'] ?? null) === null ? ': this is the first check' : '' }}.</p>
            @endif

            @if ($seo['top_fixes'])
                <h3>Recommended next</h3>
                <p class="sub">The fixes that would help your site most, in order.</p>
                @foreach ($seo['top_fixes'] as $n => $f)
                    <div class="fix">
                        <div class="fix-title">{{ $n + 1 }}. {{ $f['title'] }}</div>
                        @if ($f['recommendation'])<p class="small" style="margin-top:1.2mm;color:#3d4046">{{ \Illuminate\Support\Str::limit($f['recommendation'], 200) }}</p>@endif
                        @if ($f['affected_pages'] > 0)<p class="small muted" style="margin-top:1mm">{{ number_format($f['affected_pages']) }} {{ $f['affected_pages'] === 1 ? 'page' : 'pages' }} affected</p>@endif
                    </div>
                @endforeach
                <p class="sub" style="margin-top:3mm">Want these done? Reply to the report e-mail for a quote.</p>
            @endif
        @else
            <p class="sub" style="margin-top:4mm">{{ $m['seo_note'] ?? 'No SEO check this month.' }}</p>
        @endif
    </div>
    @include('reports.partials.foot', ['n' => 4 + $after])
</div>

{{-- Page 5: work done and next steps --}}
<div class="page last">
    @include('reports.partials.top')
    <div class="section" style="margin-top:8mm">
        <h2>Work done this month</h2>
        <div class="note-box">@if (filled($r->work_notes)){!! nl2br(e($r->work_notes)) !!}@else<span class="muted">Routine checks of uptime, security certificate, domain and search health.</span>@endif</div>
    </div>
    <div class="section">
        <h2>Next month</h2>
        <div class="note-box">@if (filled($r->next_notes)){!! nl2br(e($r->next_notes)) !!}@else<span class="muted">We keep watching around the clock and tell you if anything needs your attention.</span>@endif</div>
    </div>
    <div class="section">
        <h2>Contact</h2>
        <table class="contact">
            <tr><td style="width:30mm" class="muted">Name</td><td><b>{{ $contact['name'] }}</b></td></tr>
            @if ($contact['email'])<tr><td class="muted">E-mail</td><td>{{ $contact['email'] }}</td></tr>@endif
            @if ($contact['whatsapp'])<tr><td class="muted">WhatsApp</td><td>{{ $contact['whatsapp'] }}</td></tr>@endif
            <tr><td class="muted">Website</td><td>{{ $brand['url_label'] }}</td></tr>
        </table>
    </div>
    <div class="section">
        <p class="small muted">About these numbers. Uptime and response times are measured from one monitoring server{{ config('seo.monitor.location') ? ' in '.config('seo.monitor.location') : '' }}, not from your visitors' devices. When our own server lost its connection, those minutes are left out rather than counted against your website. Times are East Africa Time. The SEO Health score is a technical summary of the pages we checked; it is not a Google ranking or a traffic forecast.</p>
    </div>
    @include('reports.partials.foot', ['n' => 5 + $after])
</div>

@if (! $pdf)
    <script>
        // Fit the A4 sheets to narrow screens.
        (function () { var fit = function () { document.body.style.zoom = Math.min(1, (window.innerWidth - 16) / 740); }; fit(); window.addEventListener('resize', fit); })();
    </script>
@endif
</body>
</html>
