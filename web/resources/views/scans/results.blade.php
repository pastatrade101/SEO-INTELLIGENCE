@extends('layouts.app', ['title' => 'Results for '.$scan->host])

@php
    use App\Support\ReportView as RV;
    $s = $r['summary'];
    $crawl = $r['basis']['crawl'] ?? null;
    $verdict = $v->verdict();
    $checked = (int) $s['pages_checked'];
    $seriousPages = (int) $s['pages_with_serious_issues'];
    $healthy = max(0, $checked - $seriousPages);
    $bar = $v->severityBar();
    $barTotal = max(1, array_sum(array_column($bar, 'n')));
    $changes = $v->changes();
    $cov = $r['coverage'] ?? null;
    $links = $r['link_structure'];
    $glossaryText = collect($r['action_plan'])->map(fn ($i) => $i['title'].' '.$i['recommendation'].' '.$i['impact'])->join(' ')
        .' '.collect($r['findings']['by_category'])->flatMap(fn ($c) => array_column($c['rules'], 'title'))->join(' ');
    $glossary = RV::glossary($glossaryText);
@endphp

@section('content')
    <header class="res-head">
        <div>
            <h1>{{ $scan->host }}</h1>
            <p class="res-meta">
                @if ($crawl)
                    Checked {{ \Illuminate\Support\Carbon::parse($crawl['finished_at'] ?? $crawl['started_at'])->format('j F Y, H:i') }}
                    · {{ RV::plural($crawl['pages_crawled'], 'address', 'addresses') }} visited
                    @if ($d = RV::duration($crawl['duration_seconds'])) · took {{ $d }} @endif
                @else
                    Not checked yet
                @endif
            </p>
        </div>
        <div class="res-actions no-print">
            <button type="button" class="btn btn-quiet btn-small" data-print>Print or save as PDF</button>
            <a class="btn btn-quiet btn-small" href="{{ route('scans.download', [$scan, 'markdown']) }}">Download (Markdown)</a>
            <form method="post" action="{{ route('scans.again', $scan) }}">
                @csrf
                <button class="btn btn-primary btn-small" type="submit">Check again</button>
            </form>
        </div>
    </header>

    @if ($newer)
        <p class="banner">These results come from a newer check of this site than the one you opened.</p>
    @endif
    @error('again') <p class="notice">{{ $message }}</p> @enderror

    {{-- Verdict --}}
    <section class="verdict {{ $verdict['class'] }}" aria-label="Verdict">
        <div>
            <h2 class="verdict-word">{{ $verdict['word'] }}</h2>
            <div class="verdict-lines">
                @foreach ($verdict['lines'] as $line)
                    <p>{{ $line }}</p>
                @endforeach
            </div>
            <p class="verdict-note">The verdict comes from how many pages have a serious problem. It is a technical health check, not a ranking prediction.</p>
        </div>
        @if ($checked > 0)
            <div>
                <div class="meter-label"><span>Pages</span><span>{{ number_format($checked) }}</span></div>
                <div class="meter" role="img" aria-label="{{ $healthy }} pages without serious problems, {{ $seriousPages }} with a serious problem">
                    <span class="bg-good" style="width: {{ $healthy / $checked * 100 }}%"></span>
                    @if ($seriousPages > 0)<span class="bg-high" style="width: {{ $seriousPages / $checked * 100 }}%"></span>@endif
                </div>
                <ul class="legend">
                    <li><span class="key bg-good"></span>{{ number_format($healthy) }} without serious problems</li>
                    @if ($seriousPages > 0)<li><span class="key bg-high"></span>{{ number_format($seriousPages) }} with a serious problem</li>@endif
                </ul>

                @if ($bar)
                    <div class="meter-label"><span>Open issues</span><span>{{ number_format(array_sum(array_column($bar, 'n'))) }}</span></div>
                    <div class="meter" role="img" aria-label="Open issues by severity">
                        @foreach ($bar as $seg)
                            <span class="bg-{{ $seg['key'] }}" style="width: {{ $seg['n'] / $barTotal * 100 }}%"></span>
                        @endforeach
                    </div>
                    <ul class="legend">
                        @foreach ($bar as $seg)
                            <li><span class="key bg-{{ $seg['key'] }}"></span>{{ number_format($seg['n']) }} {{ strtolower($seg['label']) }}</li>
                        @endforeach
                    </ul>
                @endif
            </div>
        @endif
    </section>

    @if ($facts = $v->facts())
        <dl class="facts">
            @foreach ($facts as $f)
                <div><dt>{{ $f['label'] }}</dt><dd>{{ $f['value'] }}</dd></div>
            @endforeach
        </dl>
    @endif

    {{-- Fix list --}}
    <h2 class="section-title">Fix these first</h2>
    @if (empty($r['action_plan']))
        <p class="section-lead">Nothing to fix right now.</p>
    @else
        <p class="section-lead">Ranked by how much each fix helps compared with the effort it takes. Start at the top.</p>
        <ol class="fixes">
            @foreach ($r['action_plan'] as $i)
                <li class="fix">
                    <span class="fix-num">{{ $loop->iteration }}</span>
                    <div>
                        <h3>{{ $i['title'] }}</h3>
                        <p class="fix-tags">
                            <span class="sev sev-{{ RV::severityClass($i['severity']) }}">{{ RV::severity($i['severity']) }}</span>
                            <span>{{ $i['example_urls'] ? RV::plural($i['affected'], 'page', 'pages') : 'Whole site' }}</span>
                            <span>{{ RV::effort($i['effort']) }}</span>
                            <span>{{ RV::kind($i['classification']) }}</span>
                            @if ($i['regressions'] > 0)<span>Came back {{ RV::plural($i['regressions'], 'time', 'times') }}</span>@endif
                        </p>
                        <p class="fix-do">{{ $i['recommendation'] }}</p>
                        <p class="fix-why"><b>Why it matters:</b> {{ $i['impact'] }}</p>
                    </div>
                    @if ($i['example_urls'])
                        <div class="fix-pages">
                            <h4>{{ $i['affected'] > count($i['example_urls']) ? 'For example' : 'Pages' }}</h4>
                            <ul class="paths">
                                @foreach ($i['example_urls'] as $u)
                                    <li><a href="{{ $u }}" target="_blank" rel="noopener noreferrer nofollow" title="{{ $u }}">{{ $v->p($u) }}</a></li>
                                @endforeach
                            </ul>
                            @if ($i['affected'] > count($i['example_urls']))
                                <p class="more">and {{ number_format($i['affected'] - count($i['example_urls'])) }} more</p>
                            @endif
                        </div>
                    @endif
                </li>
            @endforeach
        </ol>
    @endif

    {{-- Changes --}}
    @if ($changes['total'] > 0)
        <h2 class="section-title">What changed since the previous check</h2>
        <p class="section-lead">
            {{ number_format($s['changes_since_previous_crawl']['resolved']) }} fixed,
            {{ number_format($s['changes_since_previous_crawl']['opened']) }} new,
            {{ number_format($s['changes_since_previous_crawl']['regressed']) }} came back.
            “Fixed” means this check confirmed the problem is gone.
            @if ($changes['shown'] < $changes['total'])
                Showing the {{ number_format($changes['shown']) }} most serious changes.
            @endif
        </p>
        <div class="groups">
            @foreach ($changes['groups'] as $g)
                <details>
                    <summary>
                        <span class="chg chg-{{ $g['kind'] }}">{{ $g['label'] }}</span>
                        <span class="g-title">{{ $g['title'] }}</span>
                        <span class="g-count">{{ RV::plural(count($g['urls']), 'page', 'pages') }}</span>
                    </summary>
                    <div class="g-body">
                        <ul class="paths">
                            @foreach ($g['urls'] as $u)
                                <li>@if ($u)<a href="{{ $u }}" target="_blank" rel="noopener noreferrer nofollow" title="{{ $u }}">{{ $v->p($u) }}</a>@else Whole site @endif</li>
                            @endforeach
                        </ul>
                    </div>
                </details>
            @endforeach
        </div>
    @endif

    {{-- All issues --}}
    <h2 class="section-title">All open issues, by area</h2>
    @if (empty($r['findings']['by_category']))
        <p class="section-lead">No open issues.</p>
    @else
        <p class="section-lead">Everything the check found, grouped by area. Open an area to see its issues.</p>
        <div class="groups">
            @foreach ($r['findings']['by_category'] as $c)
                <details>
                    <summary>
                        <span class="sev-dots">
                            @foreach (RV::SEVERITY as $key => $label)
                                @if (($c['open'][$key] ?? 0) > 0)
                                    <span class="sev sev-{{ $key }}">{{ $c['open'][$key] }} {{ strtolower($label) }}</span>
                                @endif
                            @endforeach
                        </span>
                        <span class="g-title">{{ $c['label'] }}</span>
                        <span class="g-count">{{ RV::plural(collect($c['open'])->sum(), 'issue', 'issues') }}</span>
                    </summary>
                    <div class="g-body">
                        <table class="tbl">
                            <thead><tr><th>Issue</th><th>Severity</th><th>Type</th><th class="n">Affected</th></tr></thead>
                            <tbody>
                                @foreach ($c['rules'] as $rule)
                                    <tr>
                                        <td>{{ $rule['title'] }}</td>
                                        <td><span class="sev sev-{{ RV::severityClass($rule['severity']) }}">{{ RV::severity($rule['severity']) }}</span></td>
                                        <td class="muted">{{ RV::kind($rule['classification']) }}</td>
                                        <td class="n">{{ number_format($rule['affected']) }}</td>
                                    </tr>
                                @endforeach
                            </tbody>
                        </table>
                    </div>
                </details>
            @endforeach
        </div>
    @endif

    {{-- Worst pages --}}
    @if (! empty($r['worst_pages']))
        <h2 class="section-title">Pages with the most problems</h2>
        <div class="table-wrap">
            <table class="tbl">
                <thead><tr><th>Page</th><th class="n">Open issues</th><th class="n">Urgent or serious</th></tr></thead>
                <tbody>
                    @foreach ($r['worst_pages'] as $p)
                        <tr>
                            <td class="cell-path mono"><a href="{{ $p['url'] }}" target="_blank" rel="noopener noreferrer nofollow" title="{{ $p['url'] }}">{{ $v->p($p['url']) }}</a></td>
                            <td class="n">{{ number_format($p['open_findings']) }}</td>
                            <td class="n">{{ number_format($p['critical'] + $p['high']) }}</td>
                        </tr>
                    @endforeach
                </tbody>
            </table>
        </div>
    @endif

    {{-- Crawl --}}
    @if ($cov && $crawl)
        @php
            $k = $cov['counts'];
            $t = $cov['timing'];
            $statusRows = collect($cov['status_classes'])->map(fn ($b) => [RV::statusClass($b['key']), $b['count']]);
            $depthRows = collect($cov['depth'])->map(fn ($b) => [$b['key'] === '0' ? 'Start page' : ($b['key'] === '1' ? '1 click away' : $b['key'].' clicks away'), $b['count']]);
        @endphp
        <h2 class="section-title">How the check went</h2>
        <p class="section-lead">
            Starting at <span class="mono">{{ $v->p($crawl['start_url']) }}</span> and the sitemap, the checker found
            {{ RV::plural($crawl['pages_discovered'], 'address', 'addresses') }} and visited {{ number_format($crawl['pages_crawled']) }}@if ($crawl['pages_skipped'] > 0); {{ number_format($crawl['pages_skipped']) }} {{ $crawl['pages_skipped'] === 1 ? 'was' : 'were' }} skipped because robots.txt blocks {{ $crawl['pages_skipped'] === 1 ? 'it' : 'them' }}@endif.
        </p>

        @foreach ([['How addresses answered', $statusRows], ['Clicks from the start page', $depthRows]] as [$label, $rows])
            @if ($rows->isNotEmpty())
                <h3 style="margin-top:28px; font-size:1rem; font-weight:600">{{ $label }}</h3>
                @php($max = max(1, $rows->max(fn ($x) => $x[1])))
                <div class="hbars">
                    @foreach ($rows as [$name, $n])
                        <div class="hrow"><span>{{ $name }}</span><span class="htrack"><span style="width: {{ $n / $max * 100 }}%"></span></span><span class="hn">{{ number_format($n) }}</span></div>
                    @endforeach
                </div>
            @endif
        @endforeach

        <ul class="prose-list" style="margin-top:28px">
            <li>{{ number_format($k['indexable']) }} of {{ RV::plural($k['html_ok'], 'page', 'pages') }} can appear in search results. {{ number_format($k['non_indexable']) }} {{ $k['non_indexable'] === 1 ? 'is' : 'are' }} hidden, by a noindex tag or because {{ $k['non_indexable'] === 1 ? 'it names' : 'they name' }} another page as the main version.</li>
            <li>The sitemap lists {{ RV::plural($k['in_sitemap'], 'page', 'pages') }}. {{ number_format($k['indexable_not_in_sitemap']) }} {{ $k['indexable_not_in_sitemap'] === 1 ? 'page that can appear in search is' : 'pages that can appear in search are' }} missing from it.</li>
            @if ($t['samples'] > 0)
                <li>Response time: half the pages answered within {{ RV::seconds($t['p50_ms']) }}, 9 in 10 within {{ RV::seconds($t['p90_ms']) }}. The slowest took {{ RV::seconds($t['max_ms']) }}.</li>
            @endif
            @if ($t['avg_words'])
                <li>Pages have about {{ number_format($t['avg_words']) }} words on average.</li>
            @endif
        </ul>
    @endif

    {{-- Internal links --}}
    <h2 class="section-title">Internal links</h2>
    <p class="section-lead">
        @if ($links['orphan_pages'] == 0 && $links['deep_pages'] == 0)
            Every page is linked from another page, and none is more than three clicks from the start page.
        @else
            {{ RV::plural($links['orphan_pages'], 'page has', 'pages have') }} no links from other pages, and
            {{ RV::plural($links['deep_pages'], 'page is', 'pages are') }} more than three clicks from the start page.
        @endif
    </p>
    @if (! empty($links['top_pages']))
        <div class="table-wrap">
            <table class="tbl">
                <thead><tr><th>Pages the site links to most</th><th class="n">Links to it</th><th class="n">Share of link value</th></tr></thead>
                <tbody>
                    @foreach ($links['top_pages'] as $p)
                        <tr>
                            <td class="cell-path mono"><a href="{{ $p['url'] }}" target="_blank" rel="noopener noreferrer nofollow" title="{{ $p['url'] }}">{{ $v->p($p['url']) }}</a></td>
                            <td class="n">{{ number_format($p['inlinks'] ?? 0) }}</td>
                            <td class="n">{{ number_format($p['pagerank'] * 100, 1) }}%</td>
                        </tr>
                    @endforeach
                </tbody>
            </table>
        </div>
    @endif
    @if (! empty($links['suggestions']))
        <h3 style="margin-top:32px; font-size:1rem; font-weight:600">Links worth adding</h3>
        <p class="section-lead">These pages mention another page's topic but don't link to it. Add a link where it helps the reader.</p>
        <div class="table-wrap">
            <table class="tbl">
                <thead><tr><th>On this page</th><th>Turn these words into a link</th><th>Link to</th></tr></thead>
                <tbody>
                    @foreach ($links['suggestions'] as $o)
                        <tr>
                            <td class="mono"><a href="{{ $o['source_url'] }}" target="_blank" rel="noopener noreferrer nofollow">{{ $v->p($o['source_url']) }}</a></td>
                            <td>“{{ $o['anchor_text'] }}”</td>
                            <td class="mono"><a href="{{ $o['target_url'] }}" target="_blank" rel="noopener noreferrer nofollow">{{ $v->p($o['target_url']) }}</a></td>
                        </tr>
                    @endforeach
                </tbody>
            </table>
        </div>
    @endif

    {{-- Search Console --}}
    @if ($search = $r['search'] ?? null)
        <h2 class="section-title">Google Search performance</h2>
        <p class="section-lead">Real data from Google Search Console, {{ $search['period_start'] }} to {{ $search['period_end'] }}, compared with the 28 days before.</p>
        <div class="table-wrap">
            <table class="tbl">
                <thead><tr><th></th><th class="n">Clicks</th><th class="n">Times shown</th><th class="n">Click rate</th><th class="n">Average position</th></tr></thead>
                <tbody>
                    @foreach ([['Last 28 days', $search['current']], ['28 days before', $search['previous']]] as [$label, $tt])
                        <tr>
                            <td>{{ $label }}</td>
                            <td class="n">{{ number_format($tt['clicks']) }}</td>
                            <td class="n">{{ number_format($tt['impressions']) }}</td>
                            <td class="n">{{ $tt['ctr'] !== null ? number_format($tt['ctr'] * 100, 2).'%' : '–' }}</td>
                            <td class="n">{{ $tt['position'] !== null ? number_format($tt['position'], 1) : '–' }}</td>
                        </tr>
                    @endforeach
                </tbody>
            </table>
        </div>
    @endif

    {{-- Alerts --}}
    @if (! empty($r['monitoring']['incidents']))
        <h2 class="section-title">Alerts</h2>
        <p class="section-lead">An alert stays open until no urgent or serious issue is left.</p>
        <div class="table-wrap">
            <table class="tbl">
                <thead><tr><th>Alert</th><th>Status</th><th class="n">Opened</th></tr></thead>
                <tbody>
                    @foreach ($r['monitoring']['incidents'] as $inc)
                        <tr>
                            <td>{{ $inc['title'] }}</td>
                            <td>{{ match ($inc['status']) { 'open' => 'Open', 'acknowledged' => 'Being handled', 'resolved' => 'Closed', default => ucfirst($inc['status']) } }}</td>
                            <td class="n faint">{{ \Illuminate\Support\Carbon::parse($inc['opened_at'])->format('j M Y, H:i') }}</td>
                        </tr>
                    @endforeach
                </tbody>
            </table>
        </div>
    @endif

    {{-- Trend --}}
    @if (count($r['trend']) > 1)
        <h2 class="section-title">Progress over time</h2>
        <div class="table-wrap">
            <table class="tbl">
                <thead><tr><th>Check finished</th><th class="n">Pages</th><th class="n">New</th><th class="n">Fixed</th><th class="n">Came back</th><th class="n">Urgent + serious open</th><th class="n">All open</th></tr></thead>
                <tbody>
                    @foreach (array_reverse($r['trend']) as $tp)
                        @php($ob = $tp['open_by_severity'])
                        <tr>
                            <td>{{ $tp['finished_at'] ? \Illuminate\Support\Carbon::parse($tp['finished_at'])->format('j M Y, H:i') : '–' }}</td>
                            <td class="n">{{ number_format($tp['pages_crawled']) }}</td>
                            <td class="n">{{ number_format($tp['changes']['opened']) }}</td>
                            <td class="n">{{ number_format($tp['changes']['resolved']) }}</td>
                            <td class="n">{{ number_format($tp['changes']['regressed']) }}</td>
                            <td class="n">{{ $ob ? number_format($ob['critical'] + $ob['high']) : '–' }}</td>
                            <td class="n">{{ $ob ? number_format(array_sum($ob)) : '–' }}</td>
                        </tr>
                    @endforeach
                </tbody>
            </table>
        </div>
    @endif

    {{-- About --}}
    <h2 class="section-title">About this report</h2>
    <p class="section-lead">{{ $r['basis']['statement'] }}</p>
    @if (! empty($r['basis']['limitations']))
        <ul class="prose-list">
            @foreach ($r['basis']['limitations'] as $l)
                <li>{{ $l }}</li>
            @endforeach
        </ul>
    @endif

    <h3 style="margin-top:32px; font-size:1rem; font-weight:600">How to read it</h3>
    <dl class="terms">
        <dt>Urgent, Serious, Moderate, Minor, Note</dt><dd>How much an issue can hurt visitors or how search engines see the site, from most to least.</dd>
        <dt>Confirmed problem</dt><dd>A technical fault the checker saw directly.</dd>
        <dt>Recommended practice</dt><dd>Widely accepted advice. Following it helps; ignoring it rarely breaks anything.</dd>
        <dt>Likely problem</dt><dd>An educated guess from patterns on the site. Check before you act; it can be wrong.</dd>
        <dt>Fixed</dt><dd>Only counted when a later check confirms the problem is gone. If it returns, it shows as “came back”.</dd>
    </dl>

    @if ($glossary)
        <h3 style="margin-top:32px; font-size:1rem; font-weight:600">Words used in this report</h3>
        <dl class="terms">
            @foreach ($glossary as $term => $definition)
                <dt>{{ $term }}</dt><dd>{{ $definition }}</dd>
            @endforeach
        </dl>
    @endif
@endsection
