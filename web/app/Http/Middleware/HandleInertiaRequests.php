<?php

namespace App\Http\Middleware;

use Illuminate\Http\Request;
use Inertia\Middleware;

class HandleInertiaRequests extends Middleware
{
    /** The root template loaded on the first page visit. */
    protected $rootView = 'app';

    /**
     * Props every page receives. Validation errors are shared by Inertia
     * itself; the home link lets every page go back to the start form.
     *
     * @return array<string, mixed>
     */
    public function share(Request $request): array
    {
        return [
            ...parent::share($request),
            'app' => [
                'name' => config('app.name'),
                'home' => route('home'),
                'start' => route('scans.start'),
            ],
        ];
    }
}
