{{-- Form checks: each form's passed days, and the failed days with their reasons. --}}
<div class="section"@if ($first ?? false) style="margin-top:8mm"@endif>
    <h2>Form checks</h2>
    <p class="sub">Every morning we open each form's page and check the form is there and can send. No message is ever sent.</p>
    <table class="list" style="margin-top:4mm">
        <tr><th style="width:52mm">Form</th><th>Result</th><th style="width:36mm">Days</th></tr>
        @foreach ($forms as $f)
            <tr>
                <td><b>{{ $f['name'] }}</b><br><span class="muted small">{{ $f['page'] }}</span></td>
                <td>@if ($f['failures'])<span class="small">{!! collect($f['failures'])->map(fn ($x) => e($x))->implode('<br>') !!}</span>@else{{ $f['result'] === 'Not checked yet' ? 'Checks start the morning after it was added.' : 'Passed every day it was checked.' }}@endif</td>
                <td><span class="pill p-{{ $f['tone'] }}">{{ $f['result'] }}</span></td>
            </tr>
        @endforeach
    </table>
</div>
