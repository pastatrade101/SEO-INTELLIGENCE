<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

/**
 * Client reviews for pastatrade101.com: one row per review link. The admin
 * fills the link's fields (who it is for, privately); the client fills the
 * review through the link; the admin publishes it.
 */
return new class extends Migration
{
    public function up(): void
    {
        Schema::create('reviews', function (Blueprint $table) {
            $table->ulid('id')->primary();
            $table->string('code', 12)->unique();
            // Who the link is for, as the admin typed it (prefills the page).
            $table->string('client_name', 120);
            $table->string('client_company', 120)->nullable();
            $table->string('project', 255)->nullable();
            // Private: never on the review page or the portfolio.
            $table->string('email', 255)->nullable();
            $table->string('note', 500)->nullable();
            // new → opened → submitted → published | hidden
            $table->string('status', 20)->default('new')->index();
            // The review, as the client wants it shown.
            $table->string('name', 120)->nullable();
            $table->string('company', 120)->nullable();
            $table->unsignedTinyInteger('rating')->nullable();
            $table->text('body')->nullable();
            $table->string('language', 2)->nullable();
            $table->boolean('consent')->default(false);
            $table->timestamp('opened_at')->nullable();
            $table->timestamp('submitted_at')->nullable();
            $table->timestamp('published_at')->nullable();
            $table->timestamps();
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('reviews');
    }
};
