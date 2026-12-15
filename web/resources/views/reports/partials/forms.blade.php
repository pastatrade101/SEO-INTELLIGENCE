{{-- Form checks: each form's passed days, and the failed days with their reasons. --}}
<div class="section"@if ($first ?? false) style="margin-top:8mm"@endif>
    <h2>Form checks</h2>
    @if (collect($forms)->contains('test', true))
        <p class="sub">Every morning we open each form's page and check the form is there and can send. Once a week, as you agreed, we also send one clearly labelled test message and check that your website's reply e-mail arrives.</p>
    @else
        <p class="sub">Every morning we open each form's page and check the form is there and can send. No message is ever sent.</p>
    @endif
    <table class="list" style="margin-top:4mm">
        <tr><th style="width:52mm">Form</th><th>Result</th><th style="width:36mm">Checked</th></tr>
        @foreach ($forms as $f)
            <tr>
                <td><b>{{ $f['name'] }}</b><br><span class="muted small">{{ $f['test'] ? 'Weekly test message · ' : '' }}{{ $f['page'] }}</span></td>
                <td>@if ($f['failures'])<span class="small">{!! collect($f['failures'])->map(fn ($x) => e($x))->implode('<br>') !!}</span>@elseif ($f['test']){{ $f['result'] === 'No test yet' ? 'The first weekly test message has not gone out yet.' : 'Every test message got its reply e-mail.' }}@else{{ $f['result'] === 'Not checked yet' ? 'Checks start the morning after it was added.' : 'Passed every day it was checked.' }}@endif</td>
                <td><span class="pill p-{{ $f['tone'] }}">{{ $f['result'] }}</span></td>
            </tr>
        @endforeach
    </table>
</div>
