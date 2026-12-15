<?php

namespace Tests\Feature;

use App\Models\Scan;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

class ExampleTest extends TestCase
{
    use RefreshDatabase;

    public function test_home_page_shows_the_form(): void
    {
        $this->get('/')
            ->assertOk()
            ->assertInertia(fn (Assert $page) => $page
                ->component('Home')
                ->missing('recent')
                ->where('limits', config('seo.page_limits'))
                ->has('app.start'));
    }

    public function test_an_address_without_a_domain_is_refused_before_anything_is_fetched(): void
    {
        $this->from('/')->post('/scans', ['url' => 'not a website', 'intent' => 'own_site'])
            ->assertRedirect('/')
            ->assertSessionHasErrors('url');
    }

    public function test_private_network_addresses_are_refused(): void
    {
        $this->from('/')->post('/scans', ['url' => 'http://127.0.0.1.nip.io', 'intent' => 'own_site'])
            ->assertSessionHasErrors('url');
    }

    public function test_home_page_never_lists_other_visitors_checks(): void
    {
        Scan::create([
            'url' => 'https://private-client.example/', 'host' => 'private-client.example', 'max_pages' => 100,
            'website_id' => '11111111-1111-4111-8111-111111111111', 'crawl_id' => '22222222-2222-4222-8222-222222222222', 'status' => 'done', 'verdict' => 'Healthy',
        ]);

        $this->get('/')
            ->assertOk()
            ->assertDontSee('private-client.example')
            ->assertInertia(fn (Assert $page) => $page->component('Home')->missing('recent'));
    }
}
