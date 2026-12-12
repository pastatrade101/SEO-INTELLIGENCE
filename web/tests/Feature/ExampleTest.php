<?php

namespace Tests\Feature;

use Illuminate\Foundation\Testing\RefreshDatabase;
use Tests\TestCase;

class ExampleTest extends TestCase
{
    use RefreshDatabase;

    public function test_home_page_shows_the_form(): void
    {
        $this->get('/')
            ->assertOk()
            ->assertSee('Check any website')
            ->assertSee('Nothing checked yet');
    }

    public function test_an_address_without_a_domain_is_refused_before_anything_is_fetched(): void
    {
        $this->from('/')->post('/scans', ['url' => 'not a website'])
            ->assertRedirect('/')
            ->assertSessionHasErrors('url');
    }

    public function test_private_network_addresses_are_refused(): void
    {
        $this->from('/')->post('/scans', ['url' => 'http://127.0.0.1.nip.io'])
            ->assertSessionHasErrors('url');
    }
}
