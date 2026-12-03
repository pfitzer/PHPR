"""Writes the fixture project of the extended evaluation (ticket #69).

Usage: python make_fixtures.py <empty or new directory> [vendor classes]

The sources are fixed text; `vendor/` additionally gets generated classes (default 0) to measure a
project with a large dependency tree. The questions are in `fixture_questions.json`.
"""
import json
import pathlib
import sys

FILES = {
    "composer.json": json.dumps({"autoload": {"psr-4": {"App\\": "src/"}}}),
    "vendor/composer/installed.json": json.dumps({"packages": [{
        "name": "acme/lib", "version": "1.0.0", "install-path": "../acme/lib",
        "autoload": {"psr-4": {"Acme\\Lib\\": "src/"}}}]}),
    "vendor/composer/autoload_psr4.php": """<?php
$vendorDir = dirname(__DIR__);
$baseDir = dirname($vendorDir);
return array(
    'App\\\\' => array($baseDir . '/src'),
    'Acme\\\\Lib\\\\' => array($vendorDir . '/acme/lib/src'),
);
""",
    "vendor/acme/lib/src/Client.php": """<?php
namespace Acme\\Lib;

class Client
{
    public function send(string $body): Response
    {
        return new Response();
    }
}
""",
    "vendor/acme/lib/src/Response.php": """<?php
namespace Acme\\Lib;

class Response
{
    public function status(): int
    {
        return 200;
    }
}
""",
    "src/User.php": """<?php
namespace App;

class User
{
    public function name(): string
    {
        return 'x';
    }
}
""",
    "src/Collection.php": """<?php
namespace App;

/**
 * @template T
 */
class Collection
{
    /** @var list<T> */
    private array $items = [];

    /** @return T */
    public function first()
    {
        return $this->items[0];
    }
}
""",
    "src/Repository.php": """<?php
namespace App;

/**
 * @template T of object
 */
abstract class Repository
{
    /** @return T|null */
    public function find(int $id)
    {
        return null;
    }
}
""",
    "src/UserRepository.php": """<?php
namespace App;

/**
 * @extends Repository<User>
 */
class UserRepository extends Repository
{
}
""",
    "src/Greets.php": """<?php
namespace App;

trait Greets
{
    public function greet(): string
    {
        return 'hi';
    }
}
""",
    "src/Model.php": """<?php
namespace App;

/**
 * @property-read User $owner
 * @method User creator()
 */
class Model
{
    use Greets;

    public function __get(string $name)
    {
        return null;
    }

    public function __call(string $name, array $arguments)
    {
        return null;
    }
}
""",
    "src/Container.php": """<?php
namespace App;

class Container
{
    /**
     * @template T of object
     * @param class-string<T> $id
     * @return T
     */
    public function get(string $id): object
    {
        return new $id();
    }

    /** @return ($flag is true ? User : null) */
    public function pick(bool $flag)
    {
        return $flag ? new User() : null;
    }

    /** @return array{user: User, count: int} */
    public function shape(): array
    {
        return ['user' => new User(), 'count' => 1];
    }

    public function fluent(): static
    {
        return $this;
    }
}
""",
    "src/SubContainer.php": """<?php
namespace App;

class SubContainer extends Container
{
    public function only(): User
    {
        return new User();
    }
}
""",
    "src/Aliased.php": """<?php
namespace App;

class Aliased
{
    use Greets {
        greet as protected traitGreet;
    }

    public function run(): void
    {
        $this->traitGreet(); // trait-alias
    }
}
""",
    "src/Advanced.php": """<?php
namespace App;

class Advanced
{
    public function run(Container $c, SubContainer $sub, User $maybe = null): void
    {
        $c->get(User::class)->name(); // class-string
        $c->pick(true)->name(); // conditional
        $c->shape()['user']->name(); // array-shape
        $sub->fluent()->only(); // static-return
        array_map(fn (User $u) => $u->name(), []); // closure-param
        if ($maybe instanceof User) {
            $maybe->name(); // instanceof
        }
        $made = match (true) {
            default => new User(),
        };
        $made->name(); // match-result
    }
}
""",
    "src/Cases.php": """<?php
namespace App;

use Acme\\Lib\\Client;

class Cases
{
    /** @var Collection<User> */
    private Collection $users;

    /** @var User[] */
    private array $list = [];

    public function generics(UserRepository $repository): void
    {
        $this->users->first()->name(); // generic-return
        $repository->find(1)->name(); // generic-extends
    }

    public function phpdoc($untyped): void
    {
        /** @var User $untyped */
        $untyped->name(); // inline-var
        foreach ($this->list as $item) {
            $item->name(); // array-of
        }
        $this->make()->name(); // return-tag
    }

    /** @return User */
    private function make()
    {
        return new User();
    }

    public function traits(Model $model): void
    {
        $model->greet(); // trait-method
        $model->owner->name(); // magic-property
        $model->creator()->name(); // magic-method
    }

    public function vendor(Client $client): void
    {
        $client->send('a')->status(); // vendor-return
    }
}
""",
}


def main():
    root = pathlib.Path(sys.argv[1])
    extra = int(sys.argv[2]) if len(sys.argv) > 2 else 0
    for name, text in FILES.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8", newline="\n")
    for index in range(extra):
        path = root / "vendor" / "acme" / "lib" / "src" / f"Generated{index}.php"
        path.write_text(
            f"<?php\nnamespace Acme\\Lib;\n\nclass Generated{index}\n{{\n"
            f"    public function value{index}(): int\n    {{\n        return {index};\n    }}\n}}\n",
            encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
