{{-- Monthly reports are built and wait for the admin's review. --}}
@extends('emails.layout')

@section('body')
    <tr>
        <td class="px" style="padding:34px 36px 0;font-family:{{ $font }};">
            <p style="margin:0;font-size:12px;line-height:16px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#9a4f00;">Monthly reports · {{ $label }}</p>
            <h1 class="h1" style="margin:10px 0 0;font-size:25px;line-height:32px;font-weight:700;letter-spacing:-.01em;color:#12151b;">{{ $subject }}</h1>
            <p style="margin:12px 0 0;font-size:15px;line-height:24px;color:#4a4d53;">Add a note about the work you did, check the numbers, then approve and send each one to its client.</p>
        </td>
    </tr>
    <tr>
        <td class="px" style="padding:22px 36px 0;font-family:{{ $font }};">
            <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0">
                @foreach ($rows as $row)
                    <tr>
                        <td style="padding:12px 12px 12px 0;border-bottom:1px solid #eeeae3;font-size:15px;line-height:22px;font-weight:600;"><a href="{{ $row['link'] }}" style="color:#12151b;text-decoration:none;">{{ $row['site'] }}</a></td>
                        <td align="right" style="padding:12px 0;border-bottom:1px solid #eeeae3;font-size:13px;line-height:22px;color:#6b6e74;white-space:nowrap;">
                            @if ($row['status'] === 'failed')
                                <span style="color:#a13a33;font-weight:600;">Could not be built</span>
                            @else
                                Uptime {{ $row['uptime'] }}{{ $row['score'] !== null ? ' · SEO '.$row['score'].'/100' : '' }}
                            @endif
                        </td>
                    </tr>
                @endforeach
            </table>
        </td>
    </tr>
    <tr>
        <td class="px" style="padding:26px 36px 34px;font-family:{{ $font }};">
            <table role="presentation" cellpadding="0" cellspacing="0" border="0"><tr><td bgcolor="#12151b" style="border-radius:9px;background:#12151b;">
                <a href="{{ $link }}" style="display:inline-block;padding:12px 20px;font-family:{{ $font }};font-size:14px;line-height:20px;font-weight:600;color:#ffffff;text-decoration:none;border-radius:9px;">Review the reports</a>
            </td></tr></table>
        </td>
    </tr>
@endsection

@section('footer')
    Sent by your client site monitor once a month. Nothing goes to a client until you press Send.
@endsection
