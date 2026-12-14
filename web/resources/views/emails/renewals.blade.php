{{-- Renewal reminders, to the admin only. --}}
@extends('emails.layout')

@section('body')
    <tr>
        <td class="px" style="padding:34px 36px 0;font-family:{{ $font }};">
            <p style="margin:0;font-size:12px;line-height:16px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#9a4f00;">Renewals</p>
            <h1 class="h1" style="margin:10px 0 0;font-size:25px;line-height:32px;font-weight:700;letter-spacing:-.01em;color:#12151b;">{{ count($items) === 1 ? 'One renewal needs attention' : count($items).' renewals need attention' }}</h1>
            <p style="margin:12px 0 0;font-size:15px;line-height:24px;color:#4a4d53;">Renew these before their dates so the sites stay online. Each reminder comes once per step.</p>
        </td>
    </tr>
    <tr>
        <td class="px" style="padding:22px 36px 0;font-family:{{ $font }};">
            <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0">
                @foreach ($items as $i)
                    <tr>
                        <td style="padding:13px 12px 13px 0;border-bottom:1px solid #eeeae3;vertical-align:top;">
                            <p style="margin:0;font-size:15px;line-height:22px;font-weight:600;color:#12151b;">{{ $i['site'] }} · {{ $i['what'] }}</p>
                            <p style="margin:2px 0 0;font-size:13px;line-height:20px;color:#6b6e74;">{{ $i['client'] }}@if ($i['provider']) · {{ $i['provider'] }}@endif @if ($i['date']) · {{ $i['date'] }}@endif</p>
                            @if ($i['flags'])
                                <p style="margin:4px 0 0;font-size:13px;line-height:20px;font-weight:600;color:#a13a33;">Registry status: {{ implode(', ', $i['flags']) }}</p>
                            @endif
                        </td>
                        <td align="right" style="padding:13px 0;border-bottom:1px solid #eeeae3;vertical-align:top;white-space:nowrap;">
                            <span style="display:inline-block;padding:3px 9px;border-radius:999px;font-size:12px;line-height:18px;font-weight:700;{{ $i['urgent'] ? 'background:#fbe4e2;color:#a13a33;' : 'background:#fbefd6;color:#8a5a00;' }}">{{ $i['when'] }}</span>
                        </td>
                    </tr>
                @endforeach
            </table>
        </td>
    </tr>
    <tr>
        <td class="px" style="padding:26px 36px 34px;font-family:{{ $font }};">
            <table role="presentation" cellpadding="0" cellspacing="0" border="0"><tr><td bgcolor="#12151b" style="border-radius:9px;background:#12151b;">
                <a href="{{ $link }}" style="display:inline-block;padding:12px 20px;font-family:{{ $font }};font-size:14px;line-height:20px;font-weight:600;color:#ffffff;text-decoration:none;border-radius:9px;">Open renewals</a>
            </td></tr></table>
        </td>
    </tr>
@endsection

@section('footer')
    Sent by your client site monitor. After you renew, mark the item as renewed with its new date; domain and certificate dates update by themselves.
@endsection
